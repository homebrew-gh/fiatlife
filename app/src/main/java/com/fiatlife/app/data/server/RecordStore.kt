package com.fiatlife.app.data.server

import com.fiatlife.app.domain.model.FederalTaxTables
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import java.net.URLEncoder

/** Where a [Ledger] is kept between runs. [write] saves what differs, all of it or none of it. */
interface Shelf {
    suspend fun read(): Ledger
    suspend fun write(old: Ledger, new: Ledger)
}

/** Receipts and statements by their SHA-256, waiting to be sent or kept to be read offline. */
interface Attachments {
    fun read(sha256: String): ByteArray?
    fun write(bytes: ByteArray): String
}

/**
 * The records behind the screens. Reading never needs the network. A save is on disk when it returns
 * and is sent when the server can be reached; every request can be sent twice without harm, because
 * new records carry an `external_id` and changes the version they were made from.
 */
class RecordStore(private val shelf: Shelf, private val attachments: Attachments, private val clock: () -> Long = System::currentTimeMillis) {
    private val state = MutableStateFlow(Ledger())
    val ledger: StateFlow<Ledger> = state

    private val writing = Mutex()
    private val syncing = Mutex()
    private var opened = false

    suspend fun open(): Ledger = writing.withLock {
        if (!opened) { state.value = shelf.read().also { FederalTaxTables.setSaved(readTaxFigures(it.taxFigures)) }; opened = true }
        state.value
    }

    private suspend fun change(f: (Ledger) -> Ledger): Ledger {
        open()
        return writing.withLock {
            val old = state.value
            val new = f(old)
            if (new !== old) {
                shelf.write(old, new)
                if (new.taxFigures != old.taxFigures) FederalTaxTables.setSaved(readTaxFigures(new.taxFigures))
                state.value = new
            }
            new
        }
    }

    /** Start on a household, keeping what's here when it is the same person in the same one. */
    suspend fun enter(me: String, household: String) {
        change { if (it.me == me && it.household == household) it else Ledger(me = me, household = household) }
    }

    suspend fun clear() { change { Ledger() } }

    // ---- For the screens ----

    fun <T> watch(type: String): Flow<List<T>> = state.map { it.records(type) }.distinctUntilChanged().map { rs -> rs.mapNotNull { decode<T>(type, it) } }

    suspend fun <T> all(type: String): List<T> = open().records(type).mapNotNull { decode<T>(type, it) }

    suspend fun <T> get(type: String, id: String): T? = open().record(Key(type, id))?.let { decode<T>(type, it) }

    /** A record this version of the app can't read is left out, and left alone. */
    private fun <T> decode(type: String, rec: JsonObject): T? = runCatching { decodeRecord<T>(type, rec) }.getOrNull()

    suspend fun <T> save(type: String, value: T, was: T? = null) {
        change { it.save(type, encodeRecord(type, value), clock(), was?.let { w -> encodeRecord(type, w) }) }
    }

    suspend fun delete(type: String, id: String) { change { it.delete(Key(type, id), clock()) } }
    suspend fun set(type: String, id: String, column: String, value: JsonElement) { change { it.set(Key(type, id), mapOf(column to value), clock()) } }
    suspend fun saveSettings(values: Map<String, JsonElement>) { change { it.saveSettings(values, clock()) } }
    suspend fun settle(key: Key, mine: Boolean) { change { it.settle(key, mine) } }

    // ---- With the server ----

    /** Fetch what's new, then send what's waiting. Throws [Unreachable] or [ApiError] when it has to stop; nothing is lost by that. */
    suspend fun sync(net: Sender, upload: suspend (ByteArray) -> Unit) = syncing.withLock {
        open()
        pull(net)
        push(net, upload)
    }

    private fun home(l: Ledger = state.value) = "/households/${URLEncoder.encode(l.household, "UTF-8")}"
    private fun path(type: String, id: String? = null) = "${home()}/${RecordTypes.PLURALS.getValue(type)}" + (id?.let { "/$it" } ?: "")

    private suspend fun Sender.read(path: String) = send("GET", path, null).obj()

    private suspend fun pull(net: Sender) {
        val settings = net.read("${home()}/preferences")
        change { it.settingsArrived(settings) }
        pullTaxFigures(net)
        try {
            follow(net)
        } catch (e: ApiError) {
            // The server's history doesn't reach back to where this phone was, or it was restored from a backup.
            if (e.status != 410) throw e
            change { it.copy(cursor = null) }
            follow(net)
        }
    }

    /** The server has them from 2.5.0 on. Without them the app's own are used, so this never stops a sync. */
    private suspend fun pullTaxFigures(net: Sender) {
        val years = try {
            net.read("${home()}/tax-figures")["years"] ?: return
        } catch (e: ApiError) {
            if (e.status == 401) throw e
            return
        }
        val figures = JsonObject(mapOf("years" to years))
        change { if (it.taxFigures == figures) it else it.copy(taxFigures = figures) }
    }

    private suspend fun follow(net: Sender) {
        var cursor = state.value.cursor
        val whole = if (cursor == null) LinkedHashMap<String, JsonObject>() else null
        do {
            val page = net.read("${home()}/changes?limit=500" + (cursor?.let { "&cursor=${URLEncoder.encode(it, "UTF-8")}" } ?: ""))
            val next = page.str("next_cursor") ?: throw ApiError(0, "not_fiatlife")
            // In the order things happened: a record can be taken away and given back.
            val news = (page.objects("changed") + page.objects("removed").map { JsonObject(it + ("deleted" to JsonPrimitive(true))) })
                .sortedBy { it["pos"]?.jsonPrimitive?.longOrNull ?: 0L }
            if (whole != null) for (n in news) n.str("id")!!.let { id -> if (n.isTrue("deleted")) whole.remove(id) else whole[id] = n }
            val more = page.isTrue("more")
            cursor = next
            if (whole == null) change { l -> news.fold(l) { a, n -> if (n.isTrue("deleted")) a.gone(typeOf(n), n.str("id")!!) else a.arrived(n) }.copy(cursor = next) }
            else if (!more) change { it.replaced(whole.values.toList()).copy(cursor = next) }
        } while (more)
    }

    /** `fiatlife:bill:<id>` names the type a deleted record had. */
    private fun typeOf(marker: JsonObject): String = marker.str("ref").orEmpty().split(':', '/').firstOrNull { it in RecordTypes.PLURALS }.orEmpty()

    private suspend fun push(net: Sender, upload: suspend (ByteArray) -> Unit) {
        pushSettings(net)
        val tried = mutableMapOf<Key, Int>()
        while (true) {
            // A link between two new records takes a second turn; more than a few is a server that never agrees.
            val key = state.value.ready().firstOrNull { sendable(it, tried[it] ?: 0) } ?: return
            tried[key] = (tried[key] ?: 0) + 1
            try {
                sendOne(net, key, upload)
            } catch (e: ApiError) {
                if (e.status !in 400..499 || e.status in STOP) throw e
                refuse(key, e.code.ifEmpty { e.status.toString() })
            }
        }
    }

    private suspend fun refuse(key: Key, code: String) {
        change { l -> l.edits[key]?.let { l.put(key, it.copy(stuck = Stuck.REFUSED, code = code)) } ?: l }
    }

    private fun sendable(key: Key, tries: Int): Boolean {
        val l = state.value
        val e = l.edits.getValue(key)
        if (tries >= 5) return false
        if (e.deleted) return true
        val cols = l.wire(key) ?: return false
        return e.create || cols.isNotEmpty()
    }

    private suspend fun sendOne(net: Sender, key: Key, upload: suspend (ByteArray) -> Unit) {
        val l = state.value
        val e = l.edits.getValue(key)
        val row = l.rows[key]
        when {
            e.create -> {
                if (l.alreadyPaid(key)) { change { it.put(key, it.edits.getValue(key).copy(stuck = Stuck.PAID_THERE)) }; return }
                val cols = l.wire(key) ?: return
                sendFiles(cols, null, upload)
                mark(key, e.want)
                val body = cols + ("external_id" to JsonPrimitive("client:${key.id}")) +
                    if (key.type in CHILD_TYPES) emptyMap() else mapOf("visibility" to JsonPrimitive("household"))
                val made = try {
                    net.send("POST", path(key.type), JsonObject(body)).obj()
                } catch (x: ApiError) {
                    if (x.status != 409) throw x
                    // There is already one, made elsewhere: this becomes an edit of it.
                    pull(net)
                    if (state.value.edits[key]?.create == true) throw x
                    return
                }
                // `cols` is what was asked for, unless an earlier try got through and this is its answer.
                val first = cols.filter { (k, v) -> l.same(key.type, k, made[k], v) || made.version == 1L }
                change { it.answered(key, first.mapValues { (k, v) -> e.want[k] ?: v }, made) }
            }
            row == null -> change { it.copy(edits = it.edits - key) }
            e.deleted -> {
                try {
                    net.send("DELETE", path(key.type, row.str("id")), null)
                } catch (x: ApiError) {
                    if (x.status != 404) throw x
                }
                change { it.gone(key.type, row.str("id")!!) }
            }
            else -> {
                val cols = l.wire(key) ?: return
                sendFiles(cols, row, upload)
                mark(key, e.want.filterKeys { it in cols })
                try {
                    val now = net.send("PATCH", path(key.type, row.str("id")), JsonObject(cols + ("expected_version" to JsonPrimitive(row.version)))).obj()
                    change { it.answered(key, e.want.filterKeys { k -> k in cols }, now) }
                } catch (x: ApiError) {
                    when (x.status) {
                        404 -> change { it.gone(key.type, row.str("id")!!) }
                        409 -> {
                            val now = net.read(path(key.type, row.str("id")))
                            // The same version means it wasn't about someone else's edit.
                            if (now.version == row.version) throw x
                            change { it.arrived(now) }
                        }
                        else -> throw x
                    }
                }
            }
        }
    }

    private suspend fun mark(key: Key, sent: Map<String, JsonElement>) {
        change { l -> l.edits[key]?.let { l.put(key, it.copy(sent = sent)) } ?: l }
    }

    private suspend fun sendFiles(cols: Map<String, JsonElement>, row: JsonObject?, upload: suspend (ByteArray) -> Unit) {
        val there = row?.objects("files").orEmpty().map { it.str("sha256") }.toSet()
        for (f in (cols["files"] as? JsonArray).orEmpty().filterIsInstance<JsonObject>()) {
            val sha = f.str("sha256") ?: continue
            if (sha !in there) attachments.read(sha)?.let { upload(it) }
        }
    }

    private suspend fun pushSettings(net: Sender) {
        repeat(5) {
            val l = state.value
            val e = l.edits[PREFERENCES_KEY] ?: return
            val row = l.rows[PREFERENCES_KEY] ?: return
            val body = JsonObject(mapOf("preferences" to JsonObject((row["preferences"] as? JsonObject).orEmpty() + e.want), "expected_version" to JsonPrimitive(row.version)))
            try {
                net.send("PUT", "${home()}/preferences", body)
            } catch (x: ApiError) {
                if (x.status != 409) throw x
            }
            val now = net.read("${home()}/preferences")
            change { it.settingsArrived(now) }
        }
    }

    /** Keep this phone's version of a stuck edit. A record deleted elsewhere is brought back first. */
    suspend fun keepMine(net: Sender, key: Key) = syncing.withLock {
        val e = open().edits[key] ?: return@withLock
        val last = e.last
        if (e.stuck != Stuck.DELETED_THERE || last == null) { settle(key, true); return@withLock }
        val back = net.send("POST", "${path(key.type, last.str("id"))}/restore", null).obj()
        change { l -> l.put(key, e.copy(stuck = null, last = null)).arrived(back) }
        // What was deleted with it came back too.
        pull(net)
    }

    /** Where the server has a file: under any record that names it. */
    fun filePath(sha256: String): String? = state.value.let { l ->
        l.rows.entries.firstNotNullOfOrNull { (k, r) ->
            r.objects("files").firstOrNull { it.str("sha256") == sha256 && it.str("status") == "stored" }?.let { "${path(k.type, r.str("id"))}/files/${it.str("id")}" }
        }
    }

    private fun JsonElement.obj(): JsonObject = this as? JsonObject ?: throw ApiError(0, "not_fiatlife")

    private companion object {
        /** Not about this record: signed out, too fast, or a request that never fully arrived. */
        val STOP = setOf(401, 408, 429)
        val CHILD_TYPES = CHILDREN.values.flatten().map { it.type }.toSet()
    }
}
