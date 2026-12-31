package com.fiatlife.app.data.repository

import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.RecordTypes.BANK_ACCOUNT
import com.fiatlife.app.data.server.RecordTypes.BTC_WALLET
import com.fiatlife.app.data.server.RecordTypes.PAYCHECK_SETTINGS
import com.fiatlife.app.data.server.decodeRecord
import com.fiatlife.app.data.server.readTaxFigures
import com.fiatlife.app.domain.model.BankAccount
import com.fiatlife.app.domain.model.BitcoinWallet
import com.fiatlife.app.domain.model.Place
import com.fiatlife.app.domain.model.SalaryConfig
import com.fiatlife.app.domain.model.TaxFigures
import com.fiatlife.app.domain.model.placesFrom
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class SalaryRepository @Inject constructor(private val store: RecordStore) {

    /** Everyone's pay who shares it, by their user id. Each person has one, and only they can change it. */
    fun getEveryonesPay(): Flow<Map<String, SalaryConfig>> = store.ledger.map { l ->
        l.rowsOf(PAYCHECK_SETTINGS).mapNotNull { (key, row) -> l.record(key)?.let { (row["owner_user_id"].toString().trim('"')) to it } }.toMap()
    }.distinctUntilChanged().map { all ->
        all.mapNotNull { (who, rec) -> runCatching { who to decodeRecord<SalaryConfig>(PAYCHECK_SETTINGS, rec) }.getOrNull() }.toMap()
    }.decodeOnBackground()

    /** The tax figures saved on the server, each time they change. The calculations already use them. */
    fun taxFigures(): Flow<Map<Int, TaxFigures>> = store.ledger.map { it.taxFigures }.distinctUntilChanged().map(::readTaxFigures)

    /** Accounts pay can be sent to. */
    fun places(): Flow<List<Place>> = combine(store.watch<BankAccount>(BANK_ACCOUNT), store.watch<BitcoinWallet>(BTC_WALLET), ::placesFrom).distinctUntilChanged()

    /** The signed-in person's own. */
    fun getSalaryConfig(): Flow<SalaryConfig?> = getEveryonesPay().map { it[store.ledger.value.me] }.distinctUntilChanged()

    suspend fun saveSalaryConfig(config: SalaryConfig, was: SalaryConfig? = null) = store.save(PAYCHECK_SETTINGS, config, was)
}
