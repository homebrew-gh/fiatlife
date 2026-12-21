package com.fiatlife.app.data.repository

import android.content.Context
import com.fiatlife.app.data.server.ApiError
import com.fiatlife.app.data.server.ServerSession
import com.fiatlife.app.data.server.SyncState
import com.fiatlife.app.data.server.Unreachable
import com.fiatlife.app.data.server.explain
import com.fiatlife.app.domain.model.BtcPrice
import dagger.hilt.android.qualifiers.ApplicationContext
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.time.Instant
import javax.inject.Inject
import javax.inject.Singleton

/** The BTC price your server last fetched (once an hour): this phone asks nobody else. The last one is kept, so net worth is right offline too. */
@Singleton
class BtcPriceRepository @Inject constructor(@ApplicationContext context: Context, private val session: ServerSession) {
    private val kept = context.getSharedPreferences("btc_price", Context.MODE_PRIVATE)
    private val _price = MutableStateFlow(
        kept.getString("usd", null)?.toDoubleOrNull()?.let { BtcPrice(it, kept.getLong("as_of", 0L), kept.getString("source", null).orEmpty()) }
    )
    val price: StateFlow<BtcPrice?> = _price.asStateFlow()

    private val _error = MutableStateFlow<String?>(null)
    val error: StateFlow<String?> = _error.asStateFlow()

    /** Asks again after a sync that got through, once the price is old enough for the server to have a newer one. */
    suspend fun keepFresh(syncs: Flow<SyncState>) = syncs.map { it.lastSyncedMs }.distinctUntilChanged().collect {
        if (it > 0L && it - (_price.value?.fetchedAtMs ?: 0L) > HOUR_MS) refresh()
    }

    suspend fun refresh() {
        try {
            val p = (session.http() ?: return).send("GET", "/btc/price", null).jsonObject
            fun text(k: String) = p.getValue(k).jsonPrimitive.content
            val price = BtcPrice(text("usd").toDouble(), Instant.parse(text("as_of_utc")).toEpochMilli(), text("source"))
            _price.value = price
            kept.edit().putString("usd", text("usd")).putLong("as_of", price.fetchedAtMs).putString("source", price.source).apply()
            _error.value = null
        } catch (e: Unreachable) {
            _error.value = e.explain()
        } catch (e: ApiError) {
            _error.value = if (e.status == 404) "Your server has no BTC price yet. It asks once an hour." else "Your server couldn't give a BTC price."
        }
    }

    private companion object { const val HOUR_MS = 3_600_000L }
}
