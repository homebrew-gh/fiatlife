package com.fiatlife.app.data.repository

import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.RecordTypes.COMPANY
import com.fiatlife.app.domain.model.Biller
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import java.util.Locale
import java.util.UUID
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class BillerRepository @Inject constructor(private val store: RecordStore) {

    fun getAllBillers(): Flow<List<Biller>> = store.watch<Biller>(COMPANY).map { list -> list.map(::named).sortedBy { it.name.lowercase() } }.decodeOnBackground()

    /** The server doesn't keep the name companies are matched by; it follows from the name. */
    private fun named(b: Biller) = b.copy(normalizedName = normalize(b.name))
    private suspend fun all() = store.all<Biller>(COMPANY).map(::named)

    suspend fun getById(id: String): Biller? = all().firstOrNull { it.id == id }

    suspend fun getByNormalizedName(normalizedName: String): Biller? = all().firstOrNull { it.normalizedName == normalizedName }

    suspend fun getOrCreateByName(name: String): Biller = getByNormalizedName(normalize(name)) ?: saveBiller(Biller(name = name))

    suspend fun saveBiller(biller: Biller): Biller {
        val saved = named(biller.copy(id = biller.id.ifBlank { UUID.randomUUID().toString() }, name = biller.name.trim(), updatedAt = System.currentTimeMillis()))
        store.save(COMPANY, saved)
        return saved
    }

    suspend fun linkToBill(billerId: String, billId: String) {
        getById(billerId)?.takeIf { it.linkedBillId != billId }?.let { saveBiller(it.copy(linkedBillId = billId)) }
    }

    suspend fun unlinkIfLinkedToBill(billerId: String, billId: String) {
        getById(billerId)?.takeIf { it.linkedBillId == billId }?.let { saveBiller(it.copy(linkedBillId = null)) }
    }

    suspend fun deleteById(id: String) = store.delete(COMPANY, id)

    fun normalize(name: String): String = name.trim().lowercase(Locale.US).replace(Regex("[^a-z0-9]+"), " ").trim()
}
