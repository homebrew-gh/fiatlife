package com.fiatlife.app.ui.viewmodel

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.fiatlife.app.data.repository.SalaryRepository
import com.fiatlife.app.data.repository.stateWhileSubscribed
import com.fiatlife.app.data.server.HouseholdView
import com.fiatlife.app.domain.model.*
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.*
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.UUID
import javax.inject.Inject

enum class SalaryTab { SUMMARY, WHATIF }

enum class DepositEditTarget { SUMMARY, WHATIF }

data class SalaryState(
    val config: SalaryConfig = SalaryConfig(),
    val calculation: PaycheckCalculation = PaycheckCalculation(),
    /** What the Model tab shows: the pay setup with the changes tried there, saved only when asked. */
    val trial: SalaryConfig = SalaryConfig(),
    val trialCalculation: PaycheckCalculation = PaycheckCalculation(),
    val isTrying: Boolean = false,
    /** What the server has beyond the app's own tax figures. Here so a change is worked out and shown. */
    val taxFigures: Map<Int, TaxFigures> = emptyMap(),
    /** Accounts pay can be sent to. */
    val places: List<Place> = emptyList(),
    val activeTab: SalaryTab = SalaryTab.SUMMARY,
    val annualOvertimeHours: Double = 0.0,
    val projectOvertimeForward: Boolean = true,
    val annualProjection: AnnualProjection = AnnualProjection(),
    val annualBaseProjection: AnnualProjection = AnnualProjection(),
    val summaryYear: Int = java.util.Calendar.getInstance().get(java.util.Calendar.YEAR),
    val ytdSummary: YtdSummary? = null,
    val showLogDialog: Boolean = false,
    val editingLog: PaycheckLogEntry? = null,
    val logPayDateHint: Long? = null,
    val isEditing: Boolean = false,
    val showDeductionDialog: Boolean = false,
    val showDepositDialog: Boolean = false,
    val editingDeduction: Deduction? = null,
    val editingDeposit: DirectDeposit? = null,
    val depositEditTarget: DepositEditTarget = DepositEditTarget.SUMMARY,
    val whatIfDirectDeposits: List<DirectDeposit>? = null,
    val isPreTaxDeduction: Boolean = true,
    val isSaving: Boolean = false,
    val message: String = ""
)

/** One person's shared pay, for the household to read. */
data class PersonPay(val id: String, val name: String, val shared: Boolean, val month: Double, val gross: Double, val net: Double, val logs: List<PaycheckLogEntry>)

/** [one] is true for a single person's pay, false for everyone's. */
data class HouseholdPayState(val people: List<PersonPay>, val year: Int, val one: Boolean)

@HiltViewModel
class SalaryViewModel @Inject constructor(
    private val repository: SalaryRepository,
    private val view: HouseholdView
) : ViewModel() {

    /** Set when the chosen view isn't the signed-in person's own paycheck. */
    val household: StateFlow<HouseholdPayState?> = combine(repository.getEveryonesPay(), view.people, view.person) { pay, people, person ->
        if (people.size < 2 || person == view.me) return@combine null
        val now = System.currentTimeMillis()
        val year = java.util.Calendar.getInstance().get(java.util.Calendar.YEAR)
        HouseholdPayState(people.filter { person == null || it.id == person }.map { p ->
            val config = pay[p.id]
            val logs = config?.let { SalarySummary.logsForYear(it, year) }.orEmpty()
            val month = config?.let { SalarySummary.computeMonthlyTakeHome(it, now).totalTakeHome } ?: 0.0
            PersonPay(p.id, p.name, config != null, month, logs.sumOf { it.grossPay }, logs.sumOf { it.netPay }, logs)
        }, year, person != null)
    }.stateWhileSubscribed(viewModelScope, null)

    fun openMine() = view.show(view.me)

    private val localState = MutableStateFlow(SalaryState())
    val state: StateFlow<SalaryState> = localState.asStateFlow()

    /** The saved paycheck the screen's copy was made from: the difference is what gets saved. */
    private var base = SalaryConfig()
    private var edited = false
    private var persistJob: Job? = null

    /** What was changed on the Model tab, put on top of the pay setup as that stands. */
    private var trialEdits = emptyList<(SalaryConfig) -> SalaryConfig>()

    companion object {
        private const val AUTO_SAVE_MS = 500L
    }

    init {
        viewModelScope.launch { repository.getSalaryConfig().filterNotNull().collect(::take) }
        viewModelScope.launch { repository.places().collect { places -> localState.update { it.copy(places = places) } } }
        viewModelScope.launch {
            repository.taxFigures().collect { figures ->
                localState.update { recalcAll(it.copy(taxFigures = figures, calculation = PaycheckCalculator.calculate(it.config))) }
            }
        }
    }

    /** Show the saved paycheck as it is now, unless there are edits on the way to it. */
    private fun take(saved: SalaryConfig) {
        if (edited) return
        base = saved
        localState.update { recalcAll(it.copy(config = saved, calculation = PaycheckCalculator.calculate(saved))) }
    }

    fun setActiveTab(tab: SalaryTab) {
        localState.update { it.copy(activeTab = tab) }
    }

    private fun recalcAll(state: SalaryState): SalaryState =
        recalcSummary(recalcAnnual(state))

    private fun recalcSummary(state: SalaryState): SalaryState {
        val annual = PaycheckCalculator.calculateAnnual(
            state.config,
            state.annualOvertimeHours,
            state.summaryYear
        )
        val summary = SalarySummary.summarize(
            state.config,
            state.calculation,
            annual,
            state.summaryYear,
            projectOvertimeForward = state.projectOvertimeForward
        )
        return state.copy(ytdSummary = summary)
    }

    fun setSummaryYear(year: Int) {
        localState.update { state ->
            val config = SalarySummary.applyInferredPayRatesToConfig(state.config, year)
            recalcAll(
                state.copy(
                    summaryYear = year,
                    config = config,
                    calculation = PaycheckCalculator.calculate(config)
                )
            )
        }
    }

    fun updatePayType(type: PayType) {
        updateTrial { it.copy(payType = type) }
    }

    fun updateAnnualSalary(amount: Double) {
        updateTrial { it.copy(annualSalary = amount) }
    }

    fun showLogPaycheck(entry: PaycheckLogEntry? = null, payDateHint: Long? = null) {
        localState.update {
            it.copy(
                showLogDialog = true,
                editingLog = entry,
                logPayDateHint = if (entry == null) payDateHint else null
            )
        }
    }

    fun dismissLogDialog() {
        localState.update { it.copy(showLogDialog = false, editingLog = null, logPayDateHint = null) }
    }

    fun generateMissingPaycheckLogs(year: Int) {
        updateConfig { config ->
            val entries = SalarySummary.generatePaycheckLogsForMissingDates(config, year)
            if (entries.isEmpty()) config
            else SalarySummary.applyInferredPayRatesForAllLogYears(
                config.copy(paycheckLog = config.paycheckLog + entries)
            )
        }
    }

    fun saveLogPaycheck(entry: PaycheckLogEntry) {
        val e = (if (entry.id.isEmpty()) entry.copy(id = UUID.randomUUID().toString()) else entry)
            // False, not null: a field left out keeps what the server has.
            .copy(autoGenerated = false)
        updateConfig { config ->
            val updated = config.paycheckLog.toMutableList()
            val idx = updated.indexOfFirst { it.id == e.id }
            if (idx >= 0) updated[idx] = e else updated.add(e)
            SalarySummary.applyInferredPayRatesForAllLogYears(
                config.copy(paycheckLog = updated)
            )
        }
        dismissLogDialog()
        flushPersist()
    }

    /** The usual split on paychecks that don't say where they went. */
    fun fillDeposits(ids: Set<String>) {
        updateConfig { it.fillDeposits(ids) }
        flushPersist()
    }

    fun removeLogPaycheck(id: String) {
        updateConfig { config ->
            SalarySummary.applyInferredPayRatesForAllLogYears(
                config.copy(paycheckLog = config.paycheckLog.filter { it.id != id })
            )
        }
        flushPersist()
    }

    /** Lock a finished year's paychecks. The server holds to it too. */
    fun closeYear(year: Int) {
        updateConfig { it.closeYear(year) }
        flushPersist()
    }

    fun reopenYear(year: Int) {
        updateConfig { it.reopenYear(year) }
        flushPersist()
    }

    fun addRaise() {
        updateConfig { config ->
            config.copy(
                payRateHistory = config.payRateHistory + PayRateChange(
                    id = UUID.randomUUID().toString(),
                    effectiveDate = System.currentTimeMillis(),
                    payType = config.payType,
                    hourlyRate = if (config.payType == PayType.HOURLY) config.hourlyRate else null,
                    annualSalary = if (config.payType == PayType.SALARY) config.annualSalary else null
                )
            )
        }
    }

    fun updateRaise(change: PayRateChange) {
        updateConfig { config ->
            config.copy(payRateHistory = config.payRateHistory.map {
                if (it.id == change.id) change else it
            })
        }
    }

    fun removeRaise(id: String) {
        updateConfig { config ->
            config.copy(payRateHistory = config.payRateHistory.filter { it.id != id })
        }
    }

    fun updateAnnualOvertimeHours(hours: Double) {
        localState.update { state ->
            recalcAll(state.copy(annualOvertimeHours = hours))
        }
    }

    fun setProjectOvertimeForward(enabled: Boolean) {
        localState.update { recalcAll(it.copy(projectOvertimeForward = enabled)) }
    }

    private fun recalcAnnual(state: SalaryState): SalaryState {
        val trial = trialEdits.fold(state.config.forTrying()) { config, edit -> edit(config) }
        // A tax rate typed while trying is for the usual paycheck too.
        val usual = state.config.copy(taxOverrides = trial.taxOverrides)
        val year = java.util.Calendar.getInstance().get(java.util.Calendar.YEAR)
        return state.copy(
            trial = trial,
            trialCalculation = PaycheckCalculator.calculate(trial, usual = usual),
            isTrying = trialEdits.isNotEmpty(),
            annualProjection = PaycheckCalculator.calculateAnnual(trial, state.annualOvertimeHours, year, usual),
            annualBaseProjection = PaycheckCalculator.calculateAnnual(trial, 0.0, year, usual)
        )
    }

    fun updateHourlyRate(rate: Double) {
        updateTrial { it.copy(hourlyRate = rate) }
    }

    fun updateStandardHours(hours: Double) {
        updateTrial { it.copy(standardHoursPerPeriod = hours) }
    }

    fun updateOvertimeHours(hours: Double) {
        updateTrial { it.copy(overtimeHours = hours) }
    }

    fun updateOvertimeMultiplier(multiplier: Double) {
        updateTrial { it.copy(overtimeMultiplier = multiplier) }
    }

    fun updatePayFrequency(frequency: PayFrequency) {
        updateConfig { it.copy(payFrequency = frequency) }
    }

    fun updateFirstPaydayOfYear(firstPaydayMillis: Long?) {
        updateConfig { it.copy(firstPaydayOfYearMillis = firstPaydayMillis) }
    }

    fun updateFilingStatus(status: FilingStatus) {
        updateConfig { it.copy(filingStatus = status) }
    }

    fun updateState(state: String) {
        updateConfig { it.copy(state = state) }
    }

    fun updateCounty(county: String) {
        updateConfig { it.copy(county = county) }
    }

    fun updateCustomFederalTaxRate(rate: Double?) {
        updateTrial { it.copy(taxOverrides = it.taxOverrides.copy(customFederalTaxRate = rate)) }
    }

    fun updateCustomStateTaxRate(rate: Double?) {
        updateTrial { it.copy(taxOverrides = it.taxOverrides.copy(customStateTaxRate = rate)) }
    }

    fun updateCustomCountyTaxRate(rate: Double?) {
        updateTrial { it.copy(taxOverrides = it.taxOverrides.copy(customCountyTaxRate = rate)) }
    }

    fun updateCustomSocialSecurityRate(rate: Double?) {
        updateTrial { it.copy(taxOverrides = it.taxOverrides.copy(customSocialSecurityRate = rate)) }
    }

    fun updateCustomMedicareRate(rate: Double?) {
        updateTrial { it.copy(taxOverrides = it.taxOverrides.copy(customMedicareRate = rate)) }
    }

    fun showAddDeduction(isPreTax: Boolean) {
        localState.update {
            it.copy(
                showDeductionDialog = true,
                isPreTaxDeduction = isPreTax,
                editingDeduction = null
            )
        }
    }

    fun showEditDeduction(deduction: Deduction, isPreTax: Boolean) {
        localState.update {
            it.copy(
                showDeductionDialog = true,
                isPreTaxDeduction = isPreTax,
                editingDeduction = deduction
            )
        }
    }

    fun dismissDeductionDialog() {
        localState.update { it.copy(showDeductionDialog = false, editingDeduction = null) }
    }

    fun saveDeduction(deduction: Deduction) {
        val isPreTax = localState.value.isPreTaxDeduction
        val d = if (deduction.id.isEmpty()) deduction.copy(id = UUID.randomUUID().toString()) else deduction

        updateTrial { config ->
            if (isPreTax) {
                val updated = config.preTaxDeductions.toMutableList()
                val idx = updated.indexOfFirst { it.id == d.id }
                if (idx >= 0) updated[idx] = d else updated.add(d)
                config.copy(preTaxDeductions = updated)
            } else {
                val updated = config.postTaxDeductions.toMutableList()
                val idx = updated.indexOfFirst { it.id == d.id }
                if (idx >= 0) updated[idx] = d else updated.add(d)
                config.copy(postTaxDeductions = updated)
            }
        }
        dismissDeductionDialog()
    }

    fun removeDeduction(deductionId: String, isPreTax: Boolean) {
        updateTrial { config ->
            if (isPreTax) {
                config.copy(preTaxDeductions = config.preTaxDeductions.filter { it.id != deductionId })
            } else {
                config.copy(postTaxDeductions = config.postTaxDeductions.filter { it.id != deductionId })
            }
        }
    }

    fun showAddDeposit(target: DepositEditTarget = DepositEditTarget.SUMMARY) {
        localState.update {
            it.copy(
                showDepositDialog = true,
                editingDeposit = null,
                depositEditTarget = target
            )
        }
    }

    fun showEditDeposit(
        deposit: DirectDeposit,
        target: DepositEditTarget = DepositEditTarget.SUMMARY
    ) {
        localState.update {
            it.copy(
                showDepositDialog = true,
                editingDeposit = deposit,
                depositEditTarget = target
            )
        }
    }

    fun dismissDepositDialog() {
        localState.update {
            it.copy(
                showDepositDialog = false,
                editingDeposit = null,
                depositEditTarget = DepositEditTarget.SUMMARY
            )
        }
    }

    private fun effectiveWhatIfDeposits(state: SalaryState): List<DirectDeposit> =
        state.whatIfDirectDeposits ?: state.config.directDeposits

    private fun updateWhatIfDeposits(
        state: SalaryState,
        updater: (List<DirectDeposit>) -> List<DirectDeposit>
    ): SalaryState {
        val base = effectiveWhatIfDeposits(state)
        return state.copy(whatIfDirectDeposits = updater(base))
    }

    fun saveDeposit(deposit: DirectDeposit) {
        val d = if (deposit.id.isEmpty()) deposit.copy(id = UUID.randomUUID().toString()) else deposit

        when (localState.value.depositEditTarget) {
            DepositEditTarget.SUMMARY -> updateConfig { config ->
                val updated = config.directDeposits.toMutableList()
                val idx = updated.indexOfFirst { it.id == d.id }
                if (idx >= 0) updated[idx] = d else updated.add(d)
                config.copy(directDeposits = updated)
            }
            DepositEditTarget.WHATIF -> {
                localState.update { state ->
                    updateWhatIfDeposits(state) { deposits ->
                        val updated = deposits.toMutableList()
                        val idx = updated.indexOfFirst { it.id == d.id }
                        if (idx >= 0) updated[idx] = d else updated.add(d)
                        updated
                    }
                }
            }
        }
        dismissDepositDialog()
    }

    fun removeDeposit(
        depositId: String,
        target: DepositEditTarget = DepositEditTarget.SUMMARY
    ) {
        when (target) {
            DepositEditTarget.SUMMARY -> updateConfig { config ->
                config.copy(directDeposits = config.directDeposits.filter { it.id != depositId })
            }
            DepositEditTarget.WHATIF -> {
                localState.update { state ->
                    updateWhatIfDeposits(state) { deposits ->
                        deposits.filter { it.id != depositId }
                    }
                }
            }
        }
    }

    fun resetWhatIfDirectDeposits() {
        localState.update { it.copy(whatIfDirectDeposits = null) }
    }

    fun clearMessage() {
        localState.update { it.copy(message = "") }
    }

    private fun schedulePersist() {
        persistJob?.cancel()
        persistJob = viewModelScope.launch {
            delay(AUTO_SAVE_MS)
            persistConfig()
        }
    }

    private fun flushPersist() {
        persistJob?.cancel()
        persistJob = viewModelScope.launch { persistConfig() }
    }

    private suspend fun persistConfig() = withContext(NonCancellable) {
        localState.update { it.copy(isSaving = true) }
        try {
            val now = localState.value.config
            repository.saveSalaryConfig(now, base)
            // What was typed meanwhile is a change to what was just saved.
            base = now
            edited = localState.value.config != now
            repository.getSalaryConfig().first()?.let(::take)
            localState.update { it.copy(isSaving = false) }
        } catch (e: Exception) {
            localState.update {
                it.copy(isSaving = false, message = "Error: ${e.message}")
            }
        }
    }

    private fun updateTrial(edit: (SalaryConfig) -> SalaryConfig) {
        trialEdits = trialEdits + edit
        localState.update { recalcAll(it) }
    }

    fun resetTrial() {
        trialEdits = emptyList()
        localState.update { recalcAll(it) }
    }

    /** Make what was tried the real pay setup. */
    fun saveTrial() {
        val trial = localState.value.trial
        trialEdits = emptyList()
        updateConfig { it.savingTrial(trial, UUID.randomUUID().toString()) }
        flushPersist()
        localState.update { it.copy(message = "Saved to your pay setup") }
    }

    private fun updateConfig(update: (SalaryConfig) -> SalaryConfig) {
        edited = true
        localState.update { state ->
            val newConfig = update(state.config)
            val newState = state.copy(
                config = newConfig,
                calculation = PaycheckCalculator.calculate(newConfig)
            )
            recalcAll(newState)
        }
        schedulePersist()
    }
}
