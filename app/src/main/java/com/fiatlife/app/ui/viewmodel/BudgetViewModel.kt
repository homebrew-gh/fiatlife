package com.fiatlife.app.ui.viewmodel

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.fiatlife.app.data.repository.BillRepository
import com.fiatlife.app.data.repository.BudgetRepository
import com.fiatlife.app.data.repository.SalaryRepository
import com.fiatlife.app.data.repository.stateWhileSubscribed
import com.fiatlife.app.data.server.BankFeed
import com.fiatlife.app.data.server.HouseholdView
import com.fiatlife.app.domain.model.BudgetCategoryKind
import com.fiatlife.app.domain.model.BudgetConfig
import com.fiatlife.app.domain.model.BudgetSummary
import com.fiatlife.app.domain.model.billCategoryTotals
import com.fiatlife.app.domain.model.computeBudgetSummary
import com.fiatlife.app.domain.model.currentBudgetPeriodMonth
import com.fiatlife.app.domain.model.defaultBudgetConfig
import com.fiatlife.app.domain.model.householdTakeHome
import com.fiatlife.app.domain.model.rollBudgetPeriod
import com.fiatlife.app.domain.model.savedFromPay
import com.fiatlife.app.domain.model.setCategoryBudget
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import javax.inject.Inject

data class BudgetUiState(
    val config: BudgetConfig = defaultBudgetConfig(),
    val summary: BudgetSummary = BudgetSummary(),
    val hasData: Boolean = false,
    val isSaving: Boolean = false,
    /** Purchases come from the bank, so amounts typed in are for what it doesn't show. */
    val fromBank: Boolean = false,
    /** More than one person shares this budget. */
    val together: Boolean = false,
    /** People whose pay isn't shared, so isn't counted. */
    val missingPay: List<String> = emptyList()
)

@HiltViewModel
class BudgetViewModel @Inject constructor(
    private val budgetRepository: BudgetRepository,
    billRepository: BillRepository,
    salaryRepository: SalaryRepository,
    view: HouseholdView,
    bank: BankFeed
) : ViewModel() {

    private val monthAnchor = MutableStateFlow(System.currentTimeMillis())
    /** What the screen shows, and the shared copy it was made from: the difference is what gets saved. */
    private data class Draft(val base: BudgetConfig, val config: BudgetConfig)
    private val draft = MutableStateFlow(defaultBudgetConfig().let { Draft(it, it) })
    private val isSaving = MutableStateFlow(false)
    private var persistJob: Job? = null

    init {
        MonthAnchor.startUpdates(viewModelScope, monthAnchor)
        viewModelScope.launch { budgetRepository.getBudgetConfig().filterNotNull().collect(::take) }
    }

    /** Show the shared budget as it is now, unless there are edits on the way to it. */
    private fun take(shared: BudgetConfig) {
        val now = rollBudgetPeriod(shared)
        draft.update { if (it.base == it.config) Draft(now, now) else it }
    }

    /** The household has one budget: every bill and everyone's shared pay count, whoever's figures other screens show. */
    val state: StateFlow<BudgetUiState> = combine(
        combine(draft, isSaving, bank.copy, ::Triple),
        billRepository.getAllBills(),
        combine(salaryRepository.getEveryonesPay(), salaryRepository.places(), ::Pair),
        view.people,
        monthAnchor
    ) { (d, saving, purchases), bills, (pay, places), people, anchor ->
        val summary = computeBudgetSummary(d.config, billCategoryTotals(bills, anchor), householdTakeHome(pay.values, anchor), people.map { it.id to it.name }, purchases?.spent(currentBudgetPeriodMonth(anchor)).orEmpty(), pay.values.sumOf { savedFromPay(it, places, anchor) })
        BudgetUiState(
            config = d.config,
            summary = summary,
            hasData = people.size > 1 || summary.takeHome > 0.0 || summary.billRows.any { it.actual > 0.0 } || summary.totalTarget > 0.0 || summary.totalVariableActual > 0.0,
            isSaving = saving,
            fromBank = purchases?.hasAny == true,
            together = people.size > 1,
            missingPay = people.filter { it.id !in pay }.map { it.name }
        )
    }
        .flowOn(Dispatchers.Default)
        .distinctUntilChanged()
        .stateWhileSubscribed(viewModelScope, BudgetUiState())

    fun updateTarget(key: String, kind: BudgetCategoryKind, target: Double) {
        edit { setCategoryBudget(it, key, kind, target = target) }
    }

    fun updateSpent(key: String, manualSpent: Double) {
        edit { setCategoryBudget(it, key, BudgetCategoryKind.VARIABLE, manualSpent = manualSpent) }
    }

    private fun edit(update: (BudgetConfig) -> BudgetConfig) {
        draft.update { it.copy(config = update(it.config)) }
        persistJob?.cancel()
        persistJob = viewModelScope.launch {
            delay(AUTO_SAVE_MS)
            withContext(NonCancellable) { persist() }
        }
    }

    private suspend fun persist() {
        isSaving.value = true
        try {
            val (base, now) = draft.value
            budgetRepository.saveBudgetConfig(now, base)
            // What was typed meanwhile is a change to what was just saved.
            draft.update { it.copy(base = now) }
            budgetRepository.getBudgetConfig().first()?.let(::take)
        } finally {
            isSaving.value = false
        }
    }

    private companion object { const val AUTO_SAVE_MS = 500L }
}
