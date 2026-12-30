package com.fiatlife.app.data.server

import android.content.Context
import android.content.SharedPreferences
import android.util.Log
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import com.fiatlife.app.data.nostr.NostrEvent
import com.fiatlife.app.data.nostr.NostrSigner
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonPrimitive
import java.io.File

private const val TAG = "ServerSession"

@Serializable
data class Member(val user_id: String, val username: String = "", val display_name: String = "", val role: String = "")

@Serializable
data class Household(val slug: String, val title: String = "", val role: String = "")

/** Who is signed in, where, and in which household: everything needed to open the app without the server. */
@Serializable
data class Account(
    val address: String = "",
    /** An address the person agreed to that hasn't answered yet, so that nobody has to scan twice. */
    val trying: String = "",
    val token: String? = null,
    val userId: String = "",
    val username: String = "",
    val displayName: String = "",
    val household: Household? = null,
    val members: List<Member> = emptyList()
) {
    val signedIn get() = token != null
    /** The name to show for a user id, or null for someone who has left. */
    fun nameOf(id: String?): String? = members.firstOrNull { it.user_id == id }?.display_name
}

/** What the sign-in screen says when it didn't work. */
class SignInProblem(message: String) : Exception(message)

/**
 * This phone holds changes of someone else that never reached the server, and signing in would drop them.
 * [ServerSession.signInAnyway] goes on, and [ServerSession.decline] ends the sign-in that is waiting here.
 */
class OtherPersonsChanges(val count: Int, internal val token: String) : Exception()

interface AccountShelf {
    fun read(): String?
    /** False when it couldn't be kept: the person then has to sign in again next time. */
    fun write(value: String): Boolean
}

/** Encrypted with a key that never leaves the phone's keystore. */
class EncryptedAccountShelf(context: Context) : AccountShelf {
    private val prefs: SharedPreferences? = open(context) ?: run {
        // The key was lost (a restore onto another phone does this). Start over: signing in again is all it takes.
        File(context.applicationInfo.dataDir, "shared_prefs/$NAME.xml").delete()
        open(context)
    }

    private fun open(context: Context): SharedPreferences? = runCatching {
        EncryptedSharedPreferences.create(
            context, NAME, MasterKey.Builder(context).setKeyScheme(MasterKey.KeyScheme.AES256_GCM).build(),
            EncryptedSharedPreferences.PrefKeyEncryptionScheme.AES256_SIV, EncryptedSharedPreferences.PrefValueEncryptionScheme.AES256_GCM
        ).also { it.getString("account", null) }
    }.onFailure { Log.w(TAG, "The saved sign-in can't be read: ${it.javaClass.simpleName}") }.getOrNull()

    override fun read(): String? = prefs?.getString("account", null)
    override fun write(value: String): Boolean = prefs?.edit()?.putString("account", value)?.commit() ?: false

    private companion object { const val NAME = "fiatlife_server_account" }
}

/** The server's address and the signed-in person. */
class ServerSession(private val shelf: AccountShelf, private val store: RecordStore, private val allowHttp: Boolean = false, private val forgetFiles: () -> Unit = {}) {
    private val json = Json { ignoreUnknownKeys = true }
    private val state = MutableStateFlow(shelf.read()?.let { runCatching { json.decodeFromString(Account.serializer(), it) }.getOrNull() } ?: Account())
    val account: StateFlow<Account> = state

    @Synchronized
    private fun keep(change: (Account) -> Account) {
        val a = change(state.value)
        state.value = a
        shelf.write(json.encodeToString(Account.serializer(), a))
    }

    /** The connection as the signed-in person, or null before an address is set. It keeps this sign-in, so a later one never goes to this address. */
    fun http(): ServerHttp? = state.value.let { a -> ServerHttp.parseAddress(a.address, allowHttp)?.let { url -> ServerHttp(url, { a.token }) } }

    private fun connected() = http() ?: throw SignInProblem("Enter your server's address first.")

    /** What someone typed, as the address it stands for. */
    fun readAddress(typed: String): String {
        if (AddressCode.isWireGuard(typed)) throw SignInProblem(WIREGUARD)
        return (ServerHttp.parseAddress(typed, allowHttp) ?: throw SignInProblem("That isn't an address FiatLife can use. It looks like https://your-server.local:12345"))
            .toString().trimEnd('/')
    }

    /**
     * Check that a FiatLife server answers at [typed], and use it from now on. Nothing but the question goes
     * there: at a new address the person signs in again, and what is on the phone waits for them.
     */
    suspend fun useAddress(typed: String) {
        val address = readAddress(typed)
        val url = ServerHttp.parseAddress(address, allowHttp)!!
        keep { it.copy(trying = address) }
        val http = ServerHttp(url, { null })
        val health = try {
            http.send("GET", "/health", null) as? JsonObject
        } catch (e: ApiError) {
            null
        }
        if (health?.str("app") != "fiatlife") throw SignInProblem("Something answered at that address, but it isn't FiatLife.")
        keep { it.copy(address = http.origin, trying = "", token = it.token.takeIf { _ -> it.address == http.origin }) }
    }

    suspend fun signInWithPassword(username: String, password: String) {
        val body = buildJsonObject {
            put("username", JsonPrimitive(username.trim().lowercase()))
            put("password", JsonPrimitive(password))
            put("bearer", JsonPrimitive(true))
        }
        finish(explained("That username or password is not right.") { connected().asNobody().send("POST", "/auth/login", body) })
    }

    /** Sign in with a Nostr key. The answer is a ticket for [join] when the key is invited but has no account yet. */
    suspend fun signInWithNostr(signer: NostrSigner): String? {
        val http = connected().asNobody()
        val challenge = (http.send("POST", "/auth/nostr/challenge", buildJsonObject { put("purpose", JsonPrimitive("sign_in")) }) as JsonObject).str("challenge")!!
        val tags = listOf(listOf("u", "${http.origin}/api/v1/auth/nostr/verify"), listOf("method", "POST"), listOf("challenge", challenge))
        val signed = signer.signEvent(NostrEvent.buildUnsignedJson(signer.pubkeyHex, 27235, "", tags)) ?: throw SignInProblem("The signer didn't sign. Try again and approve the request.")
        val answer = explained("The server didn't accept that signature. Check this phone's clock, then try again.") {
            http.send("POST", "/auth/nostr/verify", buildJsonObject {
                put("event", Json.parseToJsonElement(signed))
                put("bearer", JsonPrimitive(true))
            })
        }
        (answer as JsonObject).str("signup_ticket")?.let { return it }
        finish(answer)
        return null
    }

    /** Make the account of someone invited by their key. */
    suspend fun join(ticket: String, username: String, name: String) {
        val user = username.trim().lowercase()
        finish(explained("This invitation has ended or was already used. Ask for a new one.") {
            connected().asNobody().send("POST", "/invitations/accept", buildJsonObject {
                put("signup_ticket", JsonPrimitive(ticket))
                put("username", JsonPrimitive(user))
                put("display_name", JsonPrimitive(name.trim().ifEmpty { user }))
                put("bearer", JsonPrimitive(true))
            })
        })
    }

    private suspend fun finish(answer: JsonElement) {
        signIn((answer as? JsonObject)?.str("token") ?: throw SignInProblem("The server didn't finish the sign-in. Try again."), mayDrop = false)
    }

    /** Go on although the other person's changes are lost by it. */
    suspend fun signInAnyway(asked: OtherPersonsChanges) = signIn(asked.token, mayDrop = true)

    suspend fun decline(asked: OtherPersonsChanges) { runCatching { withToken(asked.token).send("POST", "/auth/logout", null) } }

    /** The sign-in only counts once all of this is known, so that nothing is sent as someone else meanwhile. */
    private suspend fun signIn(token: String, mayDrop: Boolean) {
        val who = ask(token)
        if (!mayDrop) store.open().let { l -> if (l.edits.isNotEmpty() && l.me.isNotEmpty() && l.me != who.userId) throw OtherPersonsChanges(l.edits.size, token) }
        if (who.household != null) store.enter(who.userId, who.household.slug)
        keep { who }
    }

    /** Who this is and who else is in the household, as the server has it now. */
    suspend fun refresh() {
        val token = state.value.token ?: return
        val who = ask(token)
        // They may have signed out or moved to another address meanwhile, and this sign-in must not come back.
        fun same() = state.value.let { it.token == token && it.address == who.address }
        if (same() && who.household != null) store.enter(who.userId, who.household.slug)
        keep { if (same()) who else it }
    }

    private suspend fun ask(token: String): Account {
        val at = state.value
        val http = withToken(token)
        val me = http.send("GET", "/me/profile", null) as JsonObject
        val households = (http.send("GET", "/households", null) as JsonObject).objects("households").map { json.decodeFromJsonElement(Household.serializer(), it) }
        val household = households.firstOrNull { it.slug == at.household?.slug } ?: households.firstOrNull()
        val members = household?.let { h -> (http.send("GET", "/households/${h.slug}/members", null) as JsonObject).objects("members").map { json.decodeFromJsonElement(Member.serializer(), it) } }.orEmpty()
        return at.copy(token = token, userId = me.str("id")!!, username = me.str("username").orEmpty(), displayName = me.str("display_name").orEmpty(), household = household, members = members)
    }

    /** The server no longer knows this sign-in. What's on the phone stays, for the same person to sign in to. */
    fun expired(token: String? = state.value.token) { keep { if (it.token == token) it.copy(token = null) else it } }

    /** Share all of the person's own records of these kinds, or make them private. Returns how many changed. */
    suspend fun shareAll(types: List<String>, shared: Boolean): Int {
        val body = buildJsonObject {
            put("types", JsonArray(types.map(::JsonPrimitive)))
            put("visibility", JsonPrimitive(if (shared) "household" else "private"))
        }
        val answer = connected().send("POST", "/households/${state.value.household!!.slug}/share", body) as JsonObject
        return answer["changed"]?.jsonPrimitive?.intOrNull ?: 0
    }

    suspend fun signOut() {
        runCatching { http()?.send("POST", "/auth/logout", null) }
        store.clear()
        forgetFiles()
        keep { Account(address = it.address) }
    }

    /** This sign-in at this address, to end it there after moving to another one. */
    fun leaving(): ServerHttp? = state.value.token?.let(::withToken)

    private fun withToken(token: String) = ServerHttp(connected().address, { token })

    private fun ServerHttp.asNobody() = ServerHttp(address, { null })

    private suspend fun explained(rejected: String, work: suspend () -> JsonElement): JsonElement = try {
        work()
    } catch (e: ApiError) {
        throw SignInProblem(
            when (e.status) {
                401 -> rejected
                403 -> "This key has no account here. Sign in with the key your account was made for, or ask for an invitation."
                404 -> "This invitation has ended or was already used. Ask for a new one."
                409 -> "That username is taken."
                429 -> "Too many tries. Wait a minute, then try again."
                else -> "The server said no (${e.code.ifEmpty { e.status.toString() }})."
            }
        )
    }
}

const val WIREGUARD = "That is the WireGuard code. Scan it in the WireGuard app."

/** Why the server couldn't be reached, for a person. */
fun Unreachable.explain(): String = when (reason) {
    Unreachable.Reason.UNTRUSTED_CERTIFICATE -> "This phone doesn't trust your server's certificate yet."
    Unreachable.Reason.WRONG_NAME -> "Your server's certificate isn't for this address. Use one of the addresses StartOS lists for FiatLife."
    Unreachable.Reason.NOT_FOUND -> "This phone can't find that address. A .local address works only on your home network. Away from home, use your StartTunnel address."
    Unreachable.Reason.OFFLINE -> "Your server didn't answer. Check that FiatLife is running. Away from home, check that WireGuard is on."
}
