package com.fiatlife.app.data.repository

import com.fiatlife.app.data.server.ApiError
import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.RecordTypes.BANK_ACCOUNT
import com.fiatlife.app.data.server.RecordTypes.CREDIT_ACCOUNT
import com.fiatlife.app.data.server.ServerHttp
import com.fiatlife.app.data.server.ServerSession
import com.fiatlife.app.data.server.Syncer
import com.fiatlife.app.data.server.Unreachable
import com.fiatlife.app.data.server.explain
import com.fiatlife.app.domain.model.BankAccount
import com.fiatlife.app.domain.model.CreditAccount
import com.fiatlife.app.domain.model.SimpleFin
import com.fiatlife.app.domain.model.SimpleFinAccount
import kotlinx.coroutines.delay
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import java.time.Instant
import javax.inject.Inject
import javax.inject.Singleton

sealed interface SimpleFinRefresh {
    /** SimpleFIN isn't connected on the server. */
    data object NotConnected : SimpleFinRefresh

    /** The server asked less than an hour ago; those balances are here already. */
    data class Recent(val lastFetchedAtMs: Long) : SimpleFinRefresh

    data class Fetched(
        val updatedAccounts: Int,
        /** Oldest bank balance date among linked accounts, when older than [SimpleFin.STALE_MS]. */
        val staleSinceMs: Long?,
        /** Linked accounts the fetch didn't return, so they can't update. */
        val unmatchedAccounts: List<String>
    ) : SimpleFinRefresh

    data class Failed(val message: String) : SimpleFinRefresh
}

/**
 * Has the server fetch bank balances now, instead of at its next turn (every 6 hours). The access to
 * the bank data stays on the server: this phone only sees the balances.
 */
@Singleton
class SimpleFinRepository @Inject constructor(private val session: ServerSession, private val store: RecordStore, private val syncer: Syncer) {
    private val mutex = Mutex()
    private val json = Json { ignoreUnknownKeys = true }

    @Serializable
    private data class Balance(val account_key: String, val balance: String? = null, val available_balance: String? = null, val balance_as_of_utc: String? = null)

    @Serializable
    private data class Connection(val connected: Boolean, val last_fetched_utc: String? = null, val last_result: String? = null, val queued: Boolean = false, val accounts: List<Balance> = emptyList())

    suspend fun refresh(): SimpleFinRefresh = mutex.withLock {
        try {
            val http = session.http() ?: return@withLock SimpleFinRefresh.NotConnected
            val path = "/households/${session.account.value.household?.slug ?: return@withLock SimpleFinRefresh.NotConnected}/simplefin"
            val before = http.connection("GET", path)
            if (!before.connected) return@withLock SimpleFinRefresh.NotConnected
            val asked = http.connection("POST", "$path/sync")
            if (!asked.queued) return@withLock SimpleFinRefresh.Recent(millis(asked.last_fetched_utc) ?: 0L)
            val had = linked()
            val now = settled(http, path, before) ?: return@withLock SimpleFinRefresh.Failed("SimpleFIN didn't answer. Your balances are as they were; your server tries again every 6 hours.")
            if (now.last_result == "needs_reentry") return@withLock SimpleFinRefresh.Failed("SimpleFIN needs to be connected again, in Settings in FiatLife's web app.")
            syncer.run(people = true)
            val have = linked()
            val synced = now.accounts.map { SimpleFinAccount(it.account_key, it.balance?.toDoubleOrNull(), it.available_balance?.toDoubleOrNull(), millis(it.balance_as_of_utc)) }
            val unmatched = SimpleFin.unmatchedKeys(have.keys, synced)
            SimpleFinRefresh.Fetched(
                updatedAccounts = have.count { (key, account) -> had[key]?.let { it.second != account.second } ?: false },
                staleSinceMs = SimpleFin.staleSince(have.keys, synced, System.currentTimeMillis()),
                unmatchedAccounts = have.filterKeys { it in unmatched }.map { it.value.first }
            )
        } catch (e: Unreachable) {
            SimpleFinRefresh.Failed(e.explain())
        } catch (e: ApiError) {
            SimpleFinRefresh.Failed(if (e.status == 403) "You can't refresh bank balances in this household." else "Your server couldn't ask SimpleFIN.")
        }
    }

    /** The server fetches in the background; wait for the answer to land. */
    private suspend fun settled(http: ServerHttp, path: String, before: Connection): Connection? {
        repeat(40) { i ->
            delay(if (i < 5) 500 else 1_500)
            val c = http.connection("GET", path)
            if (c.last_fetched_utc != null && c.last_fetched_utc != before.last_fetched_utc && c.last_result == "ok") return c
            if (c.last_result == "needs_reentry") return c
            if (c.last_result == "failed" && before.last_result != "failed") return null
        }
        return null
    }

    /** Linked accounts by their SimpleFIN key: name and balance. */
    private suspend fun linked(): Map<String, Pair<String, Double?>> =
        (store.all<BankAccount>(BANK_ACCOUNT).map { it.simplefinAccountKey to (it.name to it.balance) } +
            store.all<CreditAccount>(CREDIT_ACCOUNT).map { it.simplefinAccountKey to (it.name to it.currentBalance) })
            .mapNotNull { (key, account) -> key?.let { it to account } }.toMap()

    private suspend fun ServerHttp.connection(method: String, path: String): Connection =
        json.decodeFromJsonElement(Connection.serializer(), send(method, path, if (method == "POST") JsonObject(emptyMap()) else null))

    private fun millis(iso: String?): Long? = iso?.let { runCatching { Instant.parse(it).toEpochMilli() }.getOrNull() }
}
