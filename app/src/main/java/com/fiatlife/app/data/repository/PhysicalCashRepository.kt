package com.fiatlife.app.data.repository

import android.util.Log
import com.fiatlife.app.data.local.dao.PhysicalCashDao
import com.fiatlife.app.data.local.entity.PhysicalCashEntity
import com.fiatlife.app.data.nostr.NostrClient
import com.fiatlife.app.data.nostr.NostrEvent
import com.fiatlife.app.domain.model.PhysicalCash
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.util.UUID
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.math.round

private const val TAG = "PhysicalCashRepo"

@Singleton
class PhysicalCashRepository @Inject constructor(
    private val dao: PhysicalCashDao,
    private val nostrClient: NostrClient,
    private val json: Json
) {
    companion object {
        /** Same prefix as web `PHYSICAL_CASH_D_TAG_PREFIX`. */
        private const val NOSTR_D_TAG_PREFIX = "fiatlife/cash/"
    }

    private fun PhysicalCashEntity.toModel(): PhysicalCash? =
        runCatching { json.decodeFromString(PhysicalCash.serializer(), jsonData) }.getOrNull()
            ?.copy(id = id)

    private fun PhysicalCash.toEntity(): PhysicalCashEntity = PhysicalCashEntity(
        id = id,
        name = name,
        jsonData = json.encodeToString(PhysicalCash.serializer(), this)
    )

    fun getAll(): Flow<List<PhysicalCash>> =
        dao.getAll().map { entities -> entities.mapNotNull { it.toModel() } }.decodeOnBackground()

    suspend fun save(holding: PhysicalCash): PhysicalCash {
        val now = System.currentTimeMillis()
        val normalized = holding.copy(
            id = holding.id.ifEmpty { UUID.randomUUID().toString() },
            name = holding.name.trim(),
            notes = holding.notes.trim(),
            amount = round(holding.amount * 100.0) / 100.0,
            createdAt = holding.createdAt.takeIf { it > 0 } ?: now,
            updatedAt = now
        )
        dao.upsert(normalized.toEntity())
        if (nostrClient.hasSigner) {
            try {
                nostrClient.publishEncryptedAppData(
                    "$NOSTR_D_TAG_PREFIX${normalized.id}",
                    json.encodeToString(PhysicalCash.serializer(), normalized)
                )
            } catch (e: Exception) {
                Log.e(TAG, "Failed to publish physical cash: ${e.message}")
            }
        }
        return normalized
    }

    suspend fun delete(holding: PhysicalCash) {
        dao.deleteById(holding.id)
        if (nostrClient.hasSigner) {
            val dTag = "$NOSTR_D_TAG_PREFIX${holding.id}"
            try {
                nostrClient.publishEncryptedAppData(dTag, """{"deleted":true}""")
                nostrClient.publishDeletion(NostrEvent.KIND_APP_SPECIFIC_DATA, dTag)
            } catch (e: Exception) {
                Log.e(TAG, "Failed to publish physical cash deletion: ${e.message}")
            }
        }
    }

    suspend fun syncFromNostr() {
        if (!nostrClient.hasSigner) return
        try {
            withTimeout(90_000) {
                val localBefore = dao.getAll().first().associateBy { it.id }
                val deleteIds = mutableListOf<String>()
                val upsertsById = mutableMapOf<String, PhysicalCashEntity>()
                nostrClient.subscribeToAppData(dTagPrefix = NOSTR_D_TAG_PREFIX).collect { (dTag, decrypted) ->
                    val id = dTag.removePrefix(NOSTR_D_TAG_PREFIX)
                    try {
                        val obj = json.parseToJsonElement(decrypted).jsonObject
                        if (obj["deleted"]?.jsonPrimitive?.booleanOrNull == true) {
                            deleteIds.add(id)
                            upsertsById.remove(id)
                            return@collect
                        }
                        val holding = json.decodeFromString(PhysicalCash.serializer(), decrypted)
                            .let { if (it.id.isBlank()) it.copy(id = id) else it }
                        if (holding.id.isNotBlank() && holding.name.isNotBlank() && holding.amount >= 0.0) {
                            upsertsById[holding.id] = holding.toEntity()
                        }
                    } catch (e: Exception) {
                        Log.w(TAG, "Failed to parse physical cash event: ${e.message}")
                    }
                }
                dao.applySyncBatch(upsertsById.values.toList(), deleteIds)
                Log.d(TAG, "Synced ${upsertsById.size} physical cash holding(s); deleted ${deleteIds.size}")
                republishStranded(localBefore, upsertsById, deleteIds)
            }
        } catch (e: Exception) {
            Log.e(TAG, "Physical cash sync failed: ${e.message}")
        }
    }

    /** Push local holdings the relay doesn't have (original publish never delivered). */
    private suspend fun republishStranded(
        localBefore: Map<String, PhysicalCashEntity>,
        relayById: Map<String, PhysicalCashEntity>,
        deleteIds: List<String>
    ) {
        val deleted = deleteIds.toSet()
        for ((id, local) in localBefore) {
            if (id in deleted || relayById.containsKey(id)) continue
            runCatching {
                nostrClient.publishEncryptedAppData("$NOSTR_D_TAG_PREFIX$id", local.jsonData)
            }.onFailure { Log.w(TAG, "Self-heal republish failed for cash ${id.take(8)}…: ${it.message}") }
        }
    }
}
