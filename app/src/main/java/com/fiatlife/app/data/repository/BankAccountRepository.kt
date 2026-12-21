package com.fiatlife.app.data.repository

import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.RecordTypes.BANK_ACCOUNT
import com.fiatlife.app.domain.model.BankAccount
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import java.util.UUID
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class BankAccountRepository @Inject constructor(private val store: RecordStore) {

    fun getAllBankAccounts(): Flow<List<BankAccount>> = store.watch<BankAccount>(BANK_ACCOUNT).map { list -> list.sortedBy { it.name.lowercase() } }.decodeOnBackground()

    /** [was] is the copy the screen started from, so only what the person changed is saved. */
    suspend fun saveBankAccount(account: BankAccount, was: BankAccount? = null): BankAccount {
        val now = System.currentTimeMillis()
        val saved = account.copy(id = account.id.ifEmpty { UUID.randomUUID().toString() }, name = account.name.trim(), updatedAt = now)
        store.save(BANK_ACCOUNT, saved, was?.takeIf { it.id == saved.id })
        return saved
    }

    suspend fun deleteBankAccount(account: BankAccount) = store.delete(BANK_ACCOUNT, account.id)
}
