package com.fiatlife.app.data.server

import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import okhttp3.HttpUrl.Companion.toHttpUrl
import java.io.File
import java.net.ServerSocket
import java.nio.file.Files
import java.util.concurrent.TimeUnit
import java.util.zip.ZipFile

const val TEST_PASSWORD = "a made-up test password"

/**
 * A real FiatLife server for a test: a new data folder, with the made-up household of
 * `server/tests/golden/export.zip` when [golden]. [env] is what else to set for it. Build it first: `cargo build --locked` in `server/`.
 */
class TestServer(golden: Boolean = false, private val env: Map<String, String> = emptyMap()) : AutoCloseable {
    private val bin = File(System.getenv("FIATLIFE_BIN") ?: "server/target/debug/fiatlife")
    private val zip = File("server/tests/golden/export.zip")
    private val data: File = Files.createTempDirectory("fiatlife-android-test-").toFile()
    private val port = ServerSocket(0).use { it.localPort }
    val url = "http://127.0.0.1:$port"
    private var process: Process? = null

    init {
        check(bin.exists()) { "no server at $bin: run cargo build --locked in server/" }
        val pubkey = ZipFile(zip).use { z -> Regex("\"pubkey\"\\s*:\\s*\"([0-9a-f]+)\"").find(z.getInputStream(z.getEntry("manifest.json")).reader().readText())!!.groupValues[1] }
        run("$TEST_PASSWORD\n", "bootstrap", "--username", "sam", "--npub", pubkey, "--password-stdin", "--household", "home", "--title", "Home")
        if (golden) run("", "import", "--household", "home", "--user", "sam", "--zip", zip.path)
        start()
    }

    private fun run(input: String, vararg args: String) {
        val p = ProcessBuilder(listOf(bin.path) + args + listOf("--data", data.path, "--timezone", "America/New_York")).redirectErrorStream(true).start()
        p.outputStream.use { it.write(input.toByteArray()) }
        val out = p.inputStream.reader().readText()
        check(p.waitFor() == 0) { "${args[0]}: $out" }
    }

    private fun start() {
        process = ProcessBuilder(bin.path, "serve", "--data", data.path, "--listen", "127.0.0.1:$port", "--public-url", url, "--timezone", "America/New_York")
            .redirectErrorStream(true).redirectOutput(File(data, "test.log")).apply {
                // Reachable by a second name, as it is on StartOS.
                environment() += mapOf("FIATLIFE_ALSO_URLS" to "http://localhost:$port") + env
            }.start()
        repeat(100) {
            if (runCatching { ServerSocket().use { _ -> java.net.Socket("127.0.0.1", port).close() } }.isSuccess) return
            Thread.sleep(100)
        }
        error("the server didn't start")
    }

    fun signIn(username: String = "sam"): ServerHttp = runBlocking {
        val anyone = ServerHttp(url.toHttpUrl(), { null })
        val token = (anyone.send("POST", "/auth/login", json("username" to username, "password" to TEST_PASSWORD, "bearer" to true)) as JsonObject).str("token")!!
        ServerHttp(url.toHttpUrl(), { token })
    }

    /** A second member, invited by [owner]. */
    fun join(owner: ServerHttp, username: String): ServerHttp = runBlocking {
        val link = (owner.send("POST", "/households/home/invitations", json("email" to "$username@example.com", "role" to "contributor")) as JsonObject).str("link")!!
        val body = json("token" to link.substringAfter("#token="), "username" to username, "display_name" to username, "password" to TEST_PASSWORD)
        ServerHttp(url.toHttpUrl(), { null }).send("POST", "/invitations/accept", body)
        signIn(username)
    }

    /** Put rows into the server's database as its bank sync does: there is no route that adds transactions. */
    fun insert(sql: String) {
        val script = "import sqlite3, sys\ndb = sqlite3.connect(sys.argv[1], timeout=20)\ndb.executescript(sys.stdin.read())\ndb.commit()"
        val p = ProcessBuilder("python3", "-c", script, File(data, "fiatlife.db").path).redirectErrorStream(true).start()
        p.outputStream.use { it.write(sql.toByteArray()) }
        val out = p.inputStream.reader().readText()
        check(p.waitFor() == 0) { out }
    }

    override fun close() {
        process?.destroy()
        process?.waitFor(5, TimeUnit.SECONDS)
        data.deleteRecursively()
    }
}

fun json(vararg of: Pair<String, Any?>): JsonObject = JsonObject(of.associate { (k, v) ->
    k to when (v) { is JsonElement -> v; is Number -> JsonPrimitive(v); is Boolean -> JsonPrimitive(v); else -> JsonPrimitive(v as String?) }
})

/** Keeps the last written state, as the phone's disk does when the app is killed. */
class MemoryShelf(var kept: Ledger = Ledger()) : Shelf {
    override suspend fun read() = kept
    override suspend fun write(old: Ledger, new: Ledger) { kept = new }
}

class MemoryAttachments : Attachments {
    val files = mutableMapOf<String, ByteArray>()
    override fun read(sha256: String) = files[sha256]
    override fun write(bytes: ByteArray): String {
        val sha = java.security.MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
        files[sha] = bytes
        return sha
    }
}

/** One phone: a store and the connection it syncs over, which a test can cut. */
class Phone(val http: ServerHttp, val shelf: MemoryShelf = MemoryShelf(), val attachments: MemoryAttachments = MemoryAttachments()) {
    val store = RecordStore(shelf, attachments)
    /** Called before each request; [dropAnswer] throws an answer away after the server acted on it. */
    var before: suspend (String, String) -> Unit = { _, _ -> }
    var dropAnswer: (String, String) -> Boolean = { _, _ -> false }
    val sent = mutableListOf<String>()

    private val net = Sender { method, path, body ->
        before(method, path)
        if (method != "GET") sent += "$method ${path.substringAfter("/households/home")}"
        val answer = http.send(method, path, body)
        if (dropAnswer(method, path)) throw Unreachable(Unreachable.Reason.OFFLINE)
        answer
    }

    suspend fun enter(): Phone = apply {
        val me = (http.send("GET", "/me/profile", null) as JsonObject).str("id")!!
        store.enter(me, "home")
    }
    suspend fun sync() = store.sync(net) { http.upload("/households/home/files", it, "application/octet-stream") }
    suspend fun keepMine(key: Key) { store.keepMine(net, key); sync() }
    /** The app was killed and opened again. */
    fun restarted() = Phone(http, MemoryShelf(shelf.kept), attachments)
    val waiting get() = store.ledger.value.edits
}

/** Another app for the server to ask: [answer] gives the JSON for a path and an `Authorization` header, or null to refuse. */
class StandIn(private val answer: (String, String?) -> String?) : AutoCloseable {
    private val socket = ServerSocket(0, 50, java.net.InetAddress.getLoopbackAddress())
    val port = socket.localPort

    init {
        kotlin.concurrent.thread(isDaemon = true) {
            while (true) runCatching { socket.accept() }.getOrElse { return@thread }.use { s ->
                val lines = generateSequence(s.getInputStream().bufferedReader()::readLine).takeWhile { it.isNotEmpty() }.toList()
                val body = answer(lines.first().split(" ")[1], lines.firstOrNull { it.startsWith("authorization:", ignoreCase = true) }?.substringAfter(":")?.trim())
                val bytes = (body ?: "{}").toByteArray()
                s.getOutputStream().write("HTTP/1.1 ${if (body == null) "401 No" else "200 OK"}\r\nContent-Type: application/json\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n".toByteArray() + bytes)
            }
        }
    }

    override fun close() = socket.close()
}
