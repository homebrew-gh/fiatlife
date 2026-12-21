package com.fiatlife.app.data.repository

import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.RecordTypes.BTC_WALLET
import com.fiatlife.app.domain.model.BitcoinWallet
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import java.util.UUID
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class BitcoinWalletRepository @Inject constructor(private val store: RecordStore) {

    fun getAllWallets(): Flow<List<BitcoinWallet>> = store.watch<BitcoinWallet>(BTC_WALLET).map { list -> list.sortedBy { it.name.lowercase() } }.decodeOnBackground()

    /** [was] is the copy the screen started from, so only what the person changed is saved. */
    suspend fun saveWallet(wallet: BitcoinWallet, was: BitcoinWallet? = null): BitcoinWallet {
        val now = System.currentTimeMillis()
        val saved = wallet.copy(id = wallet.id.ifEmpty { UUID.randomUUID().toString() }, name = wallet.name.trim(), updatedAt = now, createdAt = wallet.createdAt.takeIf { it > 0 } ?: now)
        store.save(BTC_WALLET, saved, was?.takeIf { it.id == saved.id })
        return saved
    }

    suspend fun deleteWallet(wallet: BitcoinWallet) = store.delete(BTC_WALLET, wallet.id)
}
