package com.fiatlife.app.data.server

import android.content.Context
import android.util.Log
import androidx.hilt.work.HiltWorker
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import dagger.assisted.Assisted
import dagger.assisted.AssistedInject
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.util.concurrent.TimeUnit

private const val TAG = "Syncer"

data class SyncState(
    val busy: Boolean = false,
    /** True after the last try got through. */
    val reached: Boolean = false,
    val problem: String? = null,
    val lastSyncedMs: Long = 0L
)

/** Keeps the phone and the server in step: on opening the app, after each change, and every few minutes while it's open. */
class Syncer(private val session: ServerSession, private val store: RecordStore, private val scope: CoroutineScope, private val bank: BankFeed? = null, private val later: () -> Unit) {
    private val _state = MutableStateFlow(SyncState())
    val state: StateFlow<SyncState> = _state

    private var ticking: Job? = null

    /** Call once: sends each change soon after it's made. */
    fun start() {
        scope.launch {
            store.open()
            bank?.open()
            store.ledger.map { l -> l.edits.filterValues { it.stuck == null }.mapValues { it.value.at } }.distinctUntilChanged().collect { if (it.isNotEmpty()) run() }
        }
    }

    fun request() { scope.launch { run() } }

    /** While the app is on screen, other people's changes turn up without asking. */
    fun visible(yes: Boolean) {
        ticking?.cancel()
        if (yes) ticking = scope.launch { run(people = true); while (true) { delay(EVERY_MS); run() } }
    }

    /** True when everything got through. */
    suspend fun run(people: Boolean = false): Boolean {
        val account = session.account.value
        val http = session.http()
        if (!account.signedIn || http == null) return true
        _state.update { it.copy(busy = true) }
        val problem = try {
            if (people || account.household == null) session.refresh()
            val slug = session.account.value.household?.slug
            if (slug != null) store.sync(http) { http.upload("/households/$slug/files", it, "application/octet-stream") }
            if (slug != null) bank?.refresh(force = people)
            null
        } catch (e: Unreachable) {
            e.explain()
        } catch (e: ApiError) {
            Log.w(TAG, "sync stopped: ${e.message}")
            if (e.status == 401) { session.expired(account.token); null } else "Your server had a problem (${e.code.ifEmpty { e.status.toString() }}). Trying again later."
        }
        _state.update { SyncState(false, problem == null, problem, if (problem == null) System.currentTimeMillis() else it.lastSyncedMs) }
        if (problem != null && store.ledger.value.edits.any { it.value.stuck == null }) later()
        return problem == null
    }

    private companion object { const val EVERY_MS = 60_000L }
}

/** Sends what was changed offline once there is a network, even if the app isn't open. */
@HiltWorker
class SendLaterWorker @AssistedInject constructor(@Assisted context: Context, @Assisted params: WorkerParameters, private val syncer: Syncer, private val store: RecordStore) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        store.open()
        return if (syncer.run()) Result.success() else Result.retry()
    }

    companion object {
        fun schedule(context: Context) {
            val work = OneTimeWorkRequestBuilder<SendLaterWorker>()
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 1, TimeUnit.MINUTES)
                .build()
            WorkManager.getInstance(context).enqueueUniqueWork("send_later", ExistingWorkPolicy.KEEP, work)
        }
    }
}
