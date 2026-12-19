package com.fiatlife.app.ui.viewmodel

import android.util.Log
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.fiatlife.app.data.nostr.NostrClient
import com.fiatlife.app.data.repository.BillRepository
import com.fiatlife.app.data.repository.BillerRepository
import com.fiatlife.app.data.repository.BudgetRepository
import com.fiatlife.app.data.repository.BankAccountRepository
import com.fiatlife.app.data.repository.BitcoinWalletRepository
import com.fiatlife.app.data.repository.PhysicalCashRepository
import com.fiatlife.app.data.repository.CreditAccountRepository
import com.fiatlife.app.data.repository.CypherLogSubscriptionRepository
import com.fiatlife.app.data.repository.GoalRepository
import com.fiatlife.app.data.repository.SalaryRepository
import com.fiatlife.app.data.repository.stateWhileSubscribed
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import javax.inject.Inject

private const val TAG = "MainAppVM"

data class MainAppState(
    val isConnected: Boolean = false,
    val hasData: Boolean = false,
    val isManualSyncing: Boolean = false,
    val pendingSync: Int = 0,
    val failedSync: Int = 0
)

@HiltViewModel
class MainAppViewModel @Inject constructor(
    private val nostrClient: NostrClient,
    private val salaryRepository: SalaryRepository,
    private val billRepository: BillRepository,
    private val cypherLogSubscriptionRepository: CypherLogSubscriptionRepository,
    private val goalRepository: GoalRepository,
    private val creditAccountRepository: CreditAccountRepository,
    private val bankAccountRepository: BankAccountRepository,
    private val billerRepository: BillerRepository,
    private val budgetRepository: BudgetRepository,
    private val bitcoinWalletRepository: BitcoinWalletRepository,
    private val physicalCashRepository: PhysicalCashRepository
) : ViewModel() {

    private val _isManualSyncing = MutableStateFlow(false)
    val isManualSyncing = _isManualSyncing.asStateFlow()

    private val baseState = combine(
        nostrClient.connectionState,
        salaryRepository.observeHasData(),
        billRepository.observeHasData(),
        cypherLogSubscriptionRepository.observeHasData(),
        goalRepository.observeHasData()
    ) { connected, hasSalary, hasBills, hasCypherLog, hasGoals ->
        MainAppState(
            isConnected = connected,
            hasData = hasSalary || hasBills || hasCypherLog || hasGoals,
            isManualSyncing = false
        )
    }

    val state = combine(
        baseState,
        isManualSyncing,
        nostrClient.outbox
    ) { base, manualSyncing, outbox ->
        base.copy(
            isManualSyncing = manualSyncing,
            pendingSync = outbox.pending,
            failedSync = outbox.failed
        )
    }.stateWhileSubscribed(
        scope = viewModelScope,
        initialValue = MainAppState()
    )

    /** Retry any background relay publishes that exhausted their retries. */
    fun retryFailedSync() {
        nostrClient.retryOutbox()
    }

    /** Manual sync trigger from the top-right sync status control. */
    fun manualSyncFromRelay() {
        if (_isManualSyncing.value) return
        viewModelScope.launch {
            _isManualSyncing.update { true }
            try {
                val relayReady = nostrClient.ensureConnected(15_000)
                if (!relayReady) {
                    Log.w(TAG, "Manual sync: relay not ready after timeout")
                }
                budgetRepository.prepareForInitialRelaySync()
                // Sequential: each sync reads the whole kind-30078 stream. Parallel
                // REQs flooded the socket and the two clients diverged.
                runCatching { salaryRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Salary sync failed: ${it.message}") }
                runCatching { billRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Bill sync failed: ${it.message}") }
                runCatching { budgetRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Budget sync failed: ${it.message}") }
                runCatching { cypherLogSubscriptionRepository.syncFromRelay() }.onFailure { Log.w(TAG, "CypherLog 37004 sync failed: ${it.message}") }
                runCatching { goalRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Goal sync failed: ${it.message}") }
                runCatching { creditAccountRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Credit account sync failed: ${it.message}") }
                runCatching { bankAccountRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Bank account sync failed: ${it.message}") }
                runCatching { bitcoinWalletRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Bitcoin wallet sync failed: ${it.message}") }
                runCatching { physicalCashRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Physical cash sync failed: ${it.message}") }
                runCatching { billerRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Biller sync failed: ${it.message}") }
                runCatching { billRepository.backfillLegacyCreditLoanPayments() }
            } finally {
                _isManualSyncing.update { false }
            }
        }
    }
}
