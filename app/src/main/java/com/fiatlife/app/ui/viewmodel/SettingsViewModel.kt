package com.fiatlife.app.ui.viewmodel

import android.content.Context
import androidx.datastore.preferences.core.edit
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import com.fiatlife.app.data.notification.BillReminderWorker
import com.fiatlife.app.data.notification.KEY_NOTIF_DETAIL_LEVEL
import com.fiatlife.app.data.notification.KEY_NOTIF_ENABLED
import com.fiatlife.app.data.notification.KEY_NOTIF_REMINDER_DAYS
import com.fiatlife.app.data.notification.NotifDetailLevel
import com.fiatlife.app.data.notification.notifPrefsStore
import com.fiatlife.app.data.notification.parseReminderDays
import com.fiatlife.app.data.repository.BankAccountRepository
import com.fiatlife.app.data.repository.stateWhileSubscribed
import com.fiatlife.app.data.security.PinPrefs
import com.fiatlife.app.data.server.Account
import com.fiatlife.app.data.server.ApiError
import com.fiatlife.app.data.server.Key
import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.RecordTypes
import com.fiatlife.app.data.server.ServerSession
import com.fiatlife.app.data.server.SignInProblem
import com.fiatlife.app.data.server.SyncState
import com.fiatlife.app.data.server.Syncer
import com.fiatlife.app.data.server.Unreachable
import com.fiatlife.app.data.server.explain
import com.fiatlife.app.data.server.isTrue
import com.fiatlife.app.data.server.str
import com.fiatlife.app.domain.model.BankAccount
import dagger.hilt.android.lifecycle.HiltViewModel
import dagger.hilt.android.qualifiers.ApplicationContext
import kotlinx.coroutines.flow.*
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonPrimitive
import java.util.concurrent.TimeUnit
import javax.inject.Inject

/** One of the person's own shared records, which can be marked as both people's. */
data class JointRow(val key: Key, val name: String, val joint: Boolean)

data class ServerCard(val account: Account = Account(), val sync: SyncState = SyncState(), val unsent: Int = 0, val joint: List<JointRow> = emptyList())

data class SettingsState(
    val isPinLockEnabled: Boolean = false,
    val hasPinSet: Boolean = false,
    val billNotifEnabled: Boolean = false,
    val billNotifDetailLevel: NotifDetailLevel = NotifDetailLevel.PRIVATE,
    val billNotifReminderDays: Set<Int> = setOf(3),
    val statusMessage: String = "",
    val addressProblem: String? = null,
    val busy: Boolean = false,
    val bankAccounts: List<BankAccount> = emptyList(),
    val editingBankAccount: BankAccount? = null
)

private val JOINT_TYPES = with(RecordTypes) { listOf(BANK_ACCOUNT, CREDIT_ACCOUNT, BTC_WALLET, CASH_HOLDING, GOAL) }

@HiltViewModel
class SettingsViewModel @Inject constructor(
    @ApplicationContext private val appContext: Context,
    private val session: ServerSession,
    private val store: RecordStore,
    private val syncer: Syncer,
    private val bankAccountRepository: BankAccountRepository,
    val pinPrefs: PinPrefs
) : ViewModel() {

    private val _state = MutableStateFlow(SettingsState(isPinLockEnabled = pinPrefs.isPinLockEnabled(), hasPinSet = pinPrefs.hasPinSet()))
    val state: StateFlow<SettingsState> = _state.asStateFlow()

    val server: StateFlow<ServerCard> = combine(session.account, syncer.state, store.ledger) { account, sync, ledger ->
        val joint = JOINT_TYPES.flatMap { ledger.rowsOf(it) }
            .filter { (_, row) -> row.str("owner_user_id") == account.userId && row.str("visibility") == "household" }
            .map { (key, row) -> JointRow(key, row.str("name").orEmpty(), row.isTrue("joint")) }
        ServerCard(account, sync, ledger.edits.size, joint)
    }.stateWhileSubscribed(viewModelScope, ServerCard())

    init {
        viewModelScope.launch {
            val prefs = appContext.notifPrefsStore.data.first()
            _state.update {
                it.copy(
                    billNotifEnabled = prefs[KEY_NOTIF_ENABLED] ?: false,
                    billNotifDetailLevel = NotifDetailLevel.entries.firstOrNull { l -> l.name == prefs[KEY_NOTIF_DETAIL_LEVEL] } ?: NotifDetailLevel.PRIVATE,
                    billNotifReminderDays = parseReminderDays(prefs)
                )
            }
        }
        viewModelScope.launch {
            bankAccountRepository.getAllBankAccounts().collect { list ->
                _state.update { it.copy(bankAccounts = list) }
            }
        }
    }

    fun sync() = syncer.request()

    /** Any of the server's addresses works, so moving between home and VPN is a change here, not a new sign-in. */
    fun changeAddress(typed: String, onDone: () -> Unit) = work({ m -> copy(addressProblem = m) }) {
        session.useAddress(typed)
        syncer.request()
        onDone()
    }

    fun clearAddressProblem() = _state.update { it.copy(addressProblem = null) }

    fun share(label: String, types: List<String>, shared: Boolean) = work({ m -> copy(statusMessage = "$label: $m") }) {
        val n = session.shareAll(types, shared)
        syncer.request()
        _state.update { it.copy(statusMessage = "$label: $n record${if (n == 1) "" else "s"} ${if (shared) "shared" else "made private"}.") }
    }

    fun setJoint(key: Key, joint: Boolean) {
        viewModelScope.launch { store.set(key.type, key.id, "joint", JsonPrimitive(joint)) }
    }

    fun signOut() = viewModelScope.launch { session.signOut() }

    private fun work(say: SettingsState.(String) -> SettingsState, block: suspend () -> Unit) {
        if (_state.value.busy) return
        _state.update { it.copy(busy = true, statusMessage = "", addressProblem = null) }
        viewModelScope.launch {
            val problem = try {
                block()
                null
            } catch (e: Unreachable) {
                e.explain()
            } catch (e: SignInProblem) {
                e.message
            } catch (e: ApiError) {
                // The server changes all of them or none, and a joint account can't be private.
                if ("joint" in e.code) "nothing changed. A joint account can't be private; untick it under Joint accounts first."
                else "your server said no (${e.code.ifEmpty { e.status.toString() }})."
            }
            _state.update { s -> (if (problem == null) s else s.say(problem)).copy(busy = false) }
        }
    }

    fun setPinLockEnabled(enabled: Boolean) {
        if (enabled && !pinPrefs.hasPinSet()) return
        pinPrefs.setPinLockEnabled(enabled)
        _state.update { it.copy(isPinLockEnabled = enabled, hasPinSet = pinPrefs.hasPinSet()) }
    }

    fun onPinSet() {
        _state.update { it.copy(isPinLockEnabled = true, hasPinSet = true) }
    }

    fun setBillNotifEnabled(enabled: Boolean) {
        _state.update { it.copy(billNotifEnabled = enabled) }
        viewModelScope.launch {
            appContext.notifPrefsStore.edit { it[KEY_NOTIF_ENABLED] = enabled }
            syncNotifWorker()
        }
    }

    fun setBillNotifDetailLevel(level: NotifDetailLevel) {
        _state.update { it.copy(billNotifDetailLevel = level) }
        viewModelScope.launch {
            appContext.notifPrefsStore.edit { it[KEY_NOTIF_DETAIL_LEVEL] = level.name }
        }
    }

    /** Toggle a reminder day (1, 3, 7). Keeps at least one selected. */
    fun toggleBillNotifReminderDay(day: Int) {
        val clamped = day.coerceIn(1, 14)
        val current = _state.value.billNotifReminderDays
        val next = if (clamped in current) {
            if (current.size <= 1) current else current - clamped
        } else {
            current + clamped
        }
        val toStore = if (next.isEmpty()) setOf(3) else next
        _state.update { it.copy(billNotifReminderDays = toStore) }
        viewModelScope.launch {
            appContext.notifPrefsStore.edit {
                it[KEY_NOTIF_REMINDER_DAYS] = toStore.sorted().joinToString(",")
            }
        }
    }

    private fun syncNotifWorker() {
        val wm = WorkManager.getInstance(appContext)
        if (_state.value.billNotifEnabled) {
            val request = PeriodicWorkRequestBuilder<BillReminderWorker>(
                12, TimeUnit.HOURS
            ).build()
            wm.enqueueUniquePeriodicWork(
                "bill_reminders",
                ExistingPeriodicWorkPolicy.KEEP,
                request
            )
        } else {
            wm.cancelUniqueWork("bill_reminders")
        }
    }

    fun showAddBankAccount() {
        _state.update { it.copy(editingBankAccount = BankAccount(id = "", name = "")) }
    }

    fun showEditBankAccount(account: BankAccount) {
        _state.update { it.copy(editingBankAccount = account) }
    }

    fun dismissBankAccountDialog() {
        _state.update { it.copy(editingBankAccount = null) }
    }

    fun saveBankAccount(account: BankAccount) {
        viewModelScope.launch {
            if (account.name.isBlank()) return@launch
            bankAccountRepository.saveBankAccount(account.copy(name = account.name.trim()), _state.value.editingBankAccount)
            _state.update { it.copy(editingBankAccount = null) }
        }
    }

    fun deleteBankAccount(account: BankAccount) {
        viewModelScope.launch {
            bankAccountRepository.deleteBankAccount(account)
            _state.update { it.copy(editingBankAccount = null) }
        }
    }
}
