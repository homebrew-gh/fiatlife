package com.fiatlife.app.data.repository

import com.fiatlife.app.data.server.AttachmentFolder
import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.RecordTypes.BILL
import com.fiatlife.app.data.server.ServerSession
import com.fiatlife.app.data.server.Unreachable
import com.fiatlife.app.data.server.explain
import com.fiatlife.app.domain.model.Bill
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import java.util.UUID
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class BillRepository @Inject constructor(
    private val store: RecordStore,
    private val files: FileRepository
) {
    fun getAllBills(): Flow<List<Bill>> = store.watch<Bill>(BILL).decodeOnBackground()

    fun getBillById(id: String): Flow<Bill?> = getAllBills().map { bills -> bills.firstOrNull { it.id == id } }

    /** [was] is the bill the screen started from, so only what the person changed is saved. */
    suspend fun saveBill(bill: Bill, was: Bill? = null): Bill {
        val now = System.currentTimeMillis()
        val saved = if (bill.id.isEmpty()) bill.copy(id = UUID.randomUUID().toString(), createdAt = now, updatedAt = now) else bill.copy(updatedAt = now)
        store.save(BILL, saved, was?.takeIf { it.id == saved.id })
        return saved
    }

    suspend fun deleteBill(bill: Bill) = store.delete(BILL, bill.id)

    suspend fun uploadAttachment(data: ByteArray, contentType: String, filename: String): Result<String> = files.add(data)
    suspend fun downloadAttachment(sha256: String): Result<ByteArray> = files.get(sha256)
}

/** Receipts, statements and paystubs. A new one is kept here and goes along with the record that names it. */
@Singleton
class FileRepository @Inject constructor(
    private val folder: AttachmentFolder,
    private val store: RecordStore,
    private val session: ServerSession
) {
    suspend fun add(data: ByteArray): Result<String> = runCatching { io { folder.write(data) } }

    suspend fun get(sha256: String): Result<ByteArray> = try {
        val here = io { folder.read(sha256) }
        val path = store.filePath(sha256)
        val http = session.http()
        when {
            here != null -> Result.success(here)
            path == null || http == null -> Result.failure(Exception("This file wasn't in the import, or it hasn't reached your server yet."))
            else -> Result.success(http.download(path).also { io { folder.write(it) } })
        }
    } catch (e: CancellationException) {
        throw e
    } catch (e: Unreachable) {
        Result.failure(Exception(e.explain()))
    } catch (e: Exception) {
        Result.failure(Exception("Your server couldn't send this file."))
    }
}
