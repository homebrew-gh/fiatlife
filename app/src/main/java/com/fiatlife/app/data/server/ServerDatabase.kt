package com.fiatlife.app.data.server

import android.content.Context
import androidx.room.Dao
import androidx.room.Database
import androidx.room.Entity
import androidx.room.Insert
import androidx.room.OnConflictStrategy
import androidx.room.Query
import androidx.room.RoomDatabase
import androidx.room.Transaction
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import java.io.File
import java.security.MessageDigest

/** One part of a [Ledger]: a server row, an unsent edit, an id, or a single value. */
@Entity(tableName = "ledger", primaryKeys = ["part", "type", "id"])
data class LedgerEntity(val part: String, val type: String, val id: String, val value: String)

@Dao
interface LedgerDao {
    @Query("SELECT * FROM ledger")
    suspend fun all(): List<LedgerEntity>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun put(rows: List<LedgerEntity>)

    @Query("DELETE FROM ledger WHERE part = :part AND type = :type AND id = :id")
    suspend fun remove(part: String, type: String, id: String)

    @Transaction
    suspend fun apply(put: List<LedgerEntity>, gone: List<LedgerEntity>) {
        for (g in gone) remove(g.part, g.type, g.id)
        put(put)
    }
}

/**
 * The phone's copy of what the server holds, and what it hasn't been told yet. A file of its own: the
 * relay app's `fiatlife_db` stays on the phone as it was.
 */
@Database(entities = [LedgerEntity::class], version = 1, exportSchema = false)
abstract class ServerDatabase : RoomDatabase() {
    abstract fun ledger(): LedgerDao

    companion object { const val NAME = "fiatlife_server.db" }
}

class RoomShelf(private val dao: LedgerDao) : Shelf {
    override suspend fun read(): Ledger {
        val parts = dao.all().groupBy { it.part }
        fun one(id: String) = parts[ONE]?.firstOrNull { it.id == id }?.value
        return Ledger(
            me = one("me").orEmpty(),
            household = one("household").orEmpty(),
            cursor = one("cursor"),
            taxFigures = one("tax_figures")?.let { Json.parseToJsonElement(it).jsonObject },
            rows = parts[ROW].orEmpty().associate { Key(it.type, it.id) to Json.parseToJsonElement(it.value).jsonObject },
            edits = parts[EDIT].orEmpty().associate { Key(it.type, it.id) to Json.decodeFromString(Edit.serializer(), it.value) },
            ids = parts[ID].orEmpty().associate { it.id to it.value }
        )
    }

    override suspend fun write(old: Ledger, new: Ledger) {
        val before = flat(old)
        val after = flat(new)
        // Unchanged parts are the same objects, so this compares, and writes, only what moved.
        val put = after.filter { (k, v) -> before[k] !== v && before[k] != v }
        dao.apply(put.map { (k, v) -> LedgerEntity(k.first, k.second.type, k.second.id, text(v)) }, (before.keys - after.keys).map { LedgerEntity(it.first, it.second.type, it.second.id, "") })
    }

    private fun flat(l: Ledger): Map<Pair<String, Key>, Any> = buildMap {
        put(ONE to Key("", "me"), l.me)
        put(ONE to Key("", "household"), l.household)
        l.cursor?.let { put(ONE to Key("", "cursor"), it) }
        l.taxFigures?.let { put(ONE to Key("", "tax_figures"), it) }
        for ((k, v) in l.rows) put(ROW to k, v)
        for ((k, v) in l.edits) put(EDIT to k, v)
        for ((k, v) in l.ids) put(ID to Key("", k), v)
    }

    private fun text(v: Any) = if (v is Edit) Json.encodeToString(Edit.serializer(), v) else v.toString()

    private companion object { const val ONE = "one"; const val ROW = "row"; const val EDIT = "edit"; const val ID = "id" }
}

/** What a file is, from its first bytes: its type and the ending other apps expect. */
fun fileType(bytes: ByteArray): Pair<String, String> {
    fun at(i: Int, s: String) = bytes.size >= i + s.length && s.indices.all { bytes[i + it] == s[it].code.toByte() }
    return when {
        at(0, "%PDF") -> "application/pdf" to "pdf"
        at(1, "PNG") -> "image/png" to "png"
        at(0, "\u00FF\u00D8\u00FF") -> "image/jpeg" to "jpg"
        at(0, "GIF8") -> "image/gif" to "gif"
        at(0, "RIFF") && at(8, "WEBP") -> "image/webp" to "webp"
        at(4, "ftyphei") || at(4, "ftypmif1") -> "image/heic" to "heic"
        else -> "application/octet-stream" to "bin"
    }
}

/** Receipts and statements as files named by their hash, in the app's private folder. */
class AttachmentFolder(context: Context) : Attachments {
    private val dir = File(context.filesDir, "attachments")
    private val open = File(context.cacheDir, "open")

    override fun read(sha256: String): ByteArray? =
        sha256.takeIf { NAME.matches(it) }?.let { File(dir, it) }?.takeIf { it.exists() }?.readBytes()

    override fun write(bytes: ByteArray): String {
        val sha = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
        dir.mkdirs()
        val file = File(dir, sha)
        if (!file.exists()) {
            val part = File(dir, "$sha.part")
            part.writeBytes(bytes)
            part.renameTo(file)
        }
        return sha
    }

    fun clear() { dir.deleteRecursively(); open.deleteRecursively() }

    private companion object { val NAME = Regex("^[0-9a-f]{64}$") }
}
