package com.fiatlife.app.data.local.dao

import androidx.room.*
import com.fiatlife.app.data.local.entity.PhysicalCashEntity
import kotlinx.coroutines.flow.Flow

@Dao
interface PhysicalCashDao {
    @Query("SELECT * FROM physical_cash ORDER BY name COLLATE NOCASE ASC")
    fun getAll(): Flow<List<PhysicalCashEntity>>

    @Upsert
    suspend fun upsert(entity: PhysicalCashEntity)

    @Upsert
    suspend fun upsertAll(entities: List<PhysicalCashEntity>)

    @Transaction
    suspend fun applySyncBatch(upserts: List<PhysicalCashEntity>, deleteIds: List<String>) {
        deleteIds.forEach { deleteById(it) }
        if (upserts.isNotEmpty()) upsertAll(upserts)
    }

    @Query("DELETE FROM physical_cash WHERE id = :id")
    suspend fun deleteById(id: String)
}
