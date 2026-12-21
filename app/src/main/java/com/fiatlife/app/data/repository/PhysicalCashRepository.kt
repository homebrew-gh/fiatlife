package com.fiatlife.app.data.repository

import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.RecordTypes.CASH_HOLDING
import com.fiatlife.app.domain.model.PhysicalCash
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import java.util.UUID
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class PhysicalCashRepository @Inject constructor(private val store: RecordStore) {

    fun getAll(): Flow<List<PhysicalCash>> = store.watch<PhysicalCash>(CASH_HOLDING).map { list -> list.sortedBy { it.name.lowercase() } }.decodeOnBackground()

    /** [was] is the copy the screen started from, so only what the person changed is saved. */
    suspend fun save(holding: PhysicalCash, was: PhysicalCash? = null): PhysicalCash {
        val now = System.currentTimeMillis()
        val saved = holding.copy(id = holding.id.ifEmpty { UUID.randomUUID().toString() }, name = holding.name.trim(), updatedAt = now, createdAt = holding.createdAt.takeIf { it > 0 } ?: now)
        store.save(CASH_HOLDING, saved, was?.takeIf { it.id == saved.id })
        return saved
    }

    suspend fun delete(holding: PhysicalCash) = store.delete(CASH_HOLDING, holding.id)
}
