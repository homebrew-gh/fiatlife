package com.fiatlife.app.ui.viewmodel

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.fiatlife.app.data.repository.BankAccountRepository
import com.fiatlife.app.data.repository.BillRepository
import com.fiatlife.app.data.repository.BillerRepository
import com.fiatlife.app.data.repository.CreditAccountRepository
import com.fiatlife.app.domain.model.BankAccount
import com.fiatlife.app.domain.model.Bill
import com.fiatlife.app.domain.model.CreditAccount
import com.fiatlife.app.domain.model.CreditStatementUpdate
import com.fiatlife.app.domain.model.Biller
import com.fiatlife.app.domain.model.BillGeneralCategory
import com.fiatlife.app.domain.model.BillSubcategory
import com.fiatlife.app.domain.model.BillPayment
import com.fiatlife.app.domain.model.BillItem
import com.fiatlife.app.domain.model.StatementEntry
import com.fiatlife.app.domain.model.balanceAfterPayment
import com.fiatlife.app.data.repository.stateWhileSubscribed
import com.fiatlife.app.data.server.HouseholdView
import com.fiatlife.app.data.server.Person
import com.fiatlife.app.data.server.RecordTypes.BILL
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.*
import kotlinx.coroutines.launch
import javax.inject.Inject

/** Per-account monthly total for summary breakdown. */
data class PaymentBreakdownRow(
    val id: String,
    val name: String,
    val isCredit: Boolean,
    val total: Double
)

data class SubscriptionSubcategoryGroup(
    val subcategory: BillSubcategory,
    val bills: List<BillItem>,
    val subtotal: Double
)

data class BillsState(
    val bills: List<BillItem> = emptyList(),
    val filteredBills: List<BillItem> = emptyList(),
    val creditAccounts: List<CreditAccount> = emptyList(),
    val bankAccounts: List<BankAccount> = emptyList(),
    val billers: List<Biller> = emptyList(),
    val people: List<Person> = emptyList(),
    /** Breakdown by payment account (banks then credit cards) for summary. */
    val paymentBreakdown: List<PaymentBreakdownRow> = emptyList(),
    val paymentSubtotalBanks: Double = 0.0,
    val paymentSubtotalCredit: Double = 0.0,
    val annualPaymentBreakdown: List<PaymentBreakdownRow> = emptyList(),
    val annualPaymentSubtotalBanks: Double = 0.0,
    val annualPaymentSubtotalCredit: Double = 0.0,
    val selectedGeneralCategory: BillGeneralCategory? = null,
    /** True when there isn't a single bill, false when some only aren't listed now, null until that is known. */
    val none: Boolean? = null,
    val showAddDialog: Boolean = false,
    val editingBill: Bill? = null,
    val dialogStatementEntries: List<StatementEntry> = emptyList(),
    val navigateToBillId: String? = null,
    val totalMonthly: Double = 0.0,
    val categoryTotals: Map<BillGeneralCategory, Double> = emptyMap(),
    val totalAnnual: Double = 0.0,
    val annualCategoryTotals: Map<BillGeneralCategory, Double> = emptyMap(),
    val isSaving: Boolean = false,
    val message: String = "",
    /** Bills due in the next 7 days or overdue (all unpaid bills in that window). Credit/loan first, then by due date. */
    val billsDueInNext7Days: List<BillItem> = emptyList(),
    /** Other bills grouped by general category (excluding those in billsDueInNext7Days for the "by category" list). */
    val otherBillsByCategory: Map<BillGeneralCategory, List<BillItem>> = emptyMap(),
    /** Autopay bills whose due date has passed (for "were these paid?" prompt). */
    val pastDueAutopayBills: List<BillItem> = emptyList(),
    val showPastDueAutopayDialog: Boolean = false,
    /** Credit/loan payment dialog: item to record payment for, then amount + optional new balance. */
    val showCreditLoanPaymentDialog: BillItem? = null,
    /** Precomputed display fields for bill list cards (built off the main thread). */
    val billCardById: Map<String, BillCardUiModel> = emptyMap(),
    /** Subscription bills grouped and sorted off the main thread. */
    val subscriptionGroups: List<SubscriptionSubcategoryGroup> = emptyList()
)

@HiltViewModel
class BillsViewModel @Inject constructor(
    private val repository: BillRepository,
    private val creditAccountRepository: CreditAccountRepository,
    private val bankAccountRepository: BankAccountRepository,
    private val billerRepository: BillerRepository,
    private val view: HouseholdView
) : ViewModel() {

    private val monthAnchor = MutableStateFlow(System.currentTimeMillis())
    private val uiOverlay = MutableStateFlow(BillsUiOverlay())

    val state: StateFlow<BillsState> = run {
        MonthAnchor.startUpdates(viewModelScope, monthAnchor)
        val baseFlow = combine(
            view.shown(BILL, repository.getAllBills()) { it.id },
            creditAccountRepository.getAllCreditAccounts(),
            bankAccountRepository.getAllBankAccounts(),
            billerRepository.getAllBillers(),
            view.people
        ) { bills, creditAccounts, bankAccounts, billers, people ->
            BillsRepoInputs(
                bills.sortedBy { it.name.lowercase() }.map { BillItem(it) },
                creditAccounts, bankAccounts, billers, people
            )
        }

        combine(
            combine(baseFlow, monthAnchor) { base, anchor -> base to anchor }
                .map { (base, anchor) -> buildBillsComputed(base, anchor) }
                .flowOn(Dispatchers.Default)
                .distinctUntilChanged(),
            uiOverlay
        ) { computed, ui -> mergeBillsState(computed, ui) }
            .stateWhileSubscribed(viewModelScope, BillsState())
    }

    fun filterByGeneralCategory(generalCategory: BillGeneralCategory?) {
        uiOverlay.update { it.copy(selectedGeneralCategory = generalCategory) }
    }

    fun showAddBill() {
        uiOverlay.update {
            it.copy(
                showAddDialog = true,
                editingBill = null,
                dialogStatementEntries = emptyList()
            )
        }
    }

    fun showEditBill(item: BillItem) {
        uiOverlay.update {
            it.copy(
                showAddDialog = true,
                editingBill = item.bill,
                dialogStatementEntries = item.bill.statementEntries
            )
        }
    }

    fun dismissDialog() {
        uiOverlay.update {
            it.copy(
                showAddDialog = false,
                editingBill = null,
                dialogStatementEntries = emptyList()
            )
        }
    }

    fun clearNavigateToBillId() {
        uiOverlay.update { it.copy(navigateToBillId = null) }
    }

    fun saveBill(bill: Bill) {
        viewModelScope.launch {
            val current = state.value
            val merged = bill.copy(statementEntries = (bill.statementEntries + current.dialogStatementEntries).distinctBy { it.hash })
            uiOverlay.update { it.copy(isSaving = true) }
            try {
                val previousBill = current.editingBill
                val reconciled = reconcileNativeBillerForSave(merged, previousBill)
                val saved = repository.saveBill(reconciled, previousBill)
                val newLinkedId = saved.linkedCreditAccountId
                val oldLinkedId = previousBill?.linkedCreditAccountId
                if (oldLinkedId != null && oldLinkedId != newLinkedId) {
                    creditAccountRepository.getCreditAccountById(oldLinkedId).first()?.let { acc ->
                        creditAccountRepository.saveCreditAccount(acc.copy(linkedBillId = null))
                    }
                }
                if (newLinkedId != null) {
                    creditAccountRepository.getCreditAccountById(newLinkedId).first()?.let { acc ->
                        creditAccountRepository.saveCreditAccount(acc.copy(linkedBillId = saved.id))
                    }
                }
                previousBill?.linkedBillerId
                    ?.takeIf { it != saved.linkedBillerId }
                    ?.let { oldBillerId ->
                        billerRepository.unlinkIfLinkedToBill(oldBillerId, saved.id)
                    }
                saved.linkedBillerId?.let { billerId ->
                    billerRepository.linkToBill(billerId, saved.id)
                }
                uiOverlay.update {
                    it.copy(
                        isSaving = false,
                        showAddDialog = false,
                        editingBill = null,
                        dialogStatementEntries = emptyList(),
                        navigateToBillId = saved.id
                    )
                }
            } catch (e: Exception) {
                uiOverlay.update { it.copy(isSaving = false, message = "Error: ${e.message}") }
            }
        }
    }

    fun deleteBill(item: BillItem) {
        viewModelScope.launch {
            item.bill.linkedBillerId?.let { billerId ->
                billerRepository.unlinkIfLinkedToBill(billerId, item.bill.id)
            }
            repository.deleteBill(item.bill)
        }
    }

    /** Record a payment: add to history with amount and date, mark paid, and for credit cards reduce balance. */
    fun recordPayment(item: BillItem) {
        if (item.bill.isCreditOrLoan()) {
            uiOverlay.update { it.copy(showCreditLoanPaymentDialog = item) }
            return
        }
        viewModelScope.launch {
            recordPaymentInternal(item, item.bill.effectiveAmountDue(), null)
        }
    }

    /** Record payment for credit/loan with optional amount and new balance. If newBalance is null, amount is subtracted from current balance. */
    fun recordCreditLoanPayment(item: BillItem, amount: Double, newBalance: Double?) {
        viewModelScope.launch {
            recordPaymentInternal(item, amount, newBalance)
            uiOverlay.update { it.copy(showCreditLoanPaymentDialog = null) }
        }
    }

    fun dismissCreditLoanPaymentDialog() {
        uiOverlay.update { it.copy(showCreditLoanPaymentDialog = null) }
    }

    fun updateStatement(account: CreditAccount, update: CreditStatementUpdate) {
        viewModelScope.launch {
            uiOverlay.update { it.copy(isSaving = true) }
            try {
                creditAccountRepository.updateStatement(account, update)
                uiOverlay.update { it.copy(isSaving = false) }
            } catch (e: Exception) {
                uiOverlay.update {
                    it.copy(isSaving = false, message = "Statement update failed: ${e.message}")
                }
            }
        }
    }

    private suspend fun recordPaymentInternal(item: BillItem, amount: Double, newBalance: Double?) {
        val bill = item.bill
        val payment = BillPayment(date = System.currentTimeMillis(), amount = amount)
        val updatedCcDetails = bill.creditCardDetails?.let { cc ->
            val balance = newBalance ?: (cc.currentBalance - amount).coerceAtLeast(0.0)
            cc.copy(currentBalance = balance)
        }
        val updatedBill = bill.copy(
            paymentHistory = bill.paymentHistory + payment,
            isPaid = true,
            lastPaidDate = payment.date,
            creditCardDetails = updatedCcDetails
        )
        repository.saveBill(updatedBill, bill)
        bill.linkedCreditAccountId?.let { accountId ->
            creditAccountRepository.getCreditAccountById(accountId).first()?.let { acc ->
                val balance = newBalance ?: acc.balanceAfterPayment(amount)
                creditAccountRepository.saveCreditAccount(
                    acc.copy(currentBalance = balance),
                    inferPayment = false
                )
            }
        }
    }

    /** Mark selected past-due autopay bills as paid (logs payment, updates next due via isPaid/lastPaidDate). */
    fun markPastDueAsPaid(selected: List<BillItem>) {
        viewModelScope.launch {
            selected.forEach { item ->
                recordPaymentInternal(item, item.bill.effectiveAmountDue(), null)
            }
            uiOverlay.update { it.copy(showPastDueAutopayDialog = false) }
        }
    }

    fun showPastDueAutopayDialogIfNeeded() {
        val pastDue = state.value.pastDueAutopayBills
        if (pastDue.isNotEmpty()) uiOverlay.update { it.copy(showPastDueAutopayDialog = true) }
    }

    fun dismissPastDueAutopayDialog() {
        uiOverlay.update { it.copy(showPastDueAutopayDialog = false) }
    }

    fun clearMessage() {
        uiOverlay.update { it.copy(message = "") }
    }

    fun uploadAttachment(data: ByteArray, contentType: String, filename: String) {
        viewModelScope.launch {
            repository.uploadAttachment(data, contentType, filename)
                .onSuccess { hash ->
                    val entry = StatementEntry(hash = hash, addedAt = System.currentTimeMillis(), label = filename)
                    uiOverlay.update { it.copy(dialogStatementEntries = it.dialogStatementEntries + entry) }
                }
                .onFailure { e ->
                    uiOverlay.update { it.copy(message = "Upload failed: ${e.message}") }
                }
        }
    }

    private suspend fun reconcileNativeBillerForSave(incoming: Bill, previous: Bill?): Bill {
        val requestedName = incoming.billerName.trim()
        if (requestedName.isBlank()) {
            previous?.linkedBillerId?.let { oldId ->
                billerRepository.unlinkIfLinkedToBill(oldId, incoming.id)
            }
            return incoming.copy(linkedBillerId = null, billerName = "")
        }
        val existingById = incoming.linkedBillerId?.let { billerRepository.getById(it) }
        val finalBiller = if (existingById != null &&
            billerRepository.normalize(existingById.name) == billerRepository.normalize(requestedName)
        ) {
            if (existingById.name != requestedName) {
                billerRepository.saveBiller(existingById.copy(name = requestedName))
            } else existingById
        } else {
            billerRepository.getOrCreateByName(requestedName)
        }
        return incoming.copy(
            linkedBillerId = finalBiller.id,
            billerName = finalBiller.name
        ).let { candidate ->
            // New entry + existing linked bill for this company -> upsert the existing record.
            if (incoming.id.isNotBlank()) return@let candidate
            val linkedBillId = finalBiller.linkedBillId ?: return@let candidate
            val existing = repository.getBillById(linkedBillId).first() ?: return@let candidate
            candidate.copy(
                id = existing.id,
                createdAt = existing.createdAt,
                paymentHistory = existing.paymentHistory,
                statementEntries = existing.statementEntries,
                attachmentHashes = existing.attachmentHashes,
                // New statement/bill cycle should surface as currently due/unpaid.
                isPaid = false
            )
        }
    }
}

private data class BillsRepoInputs(
    val mergedBills: List<BillItem>,
    val creditAccounts: List<CreditAccount>,
    val bankAccounts: List<BankAccount>,
    val billers: List<Biller>,
    val people: List<Person>
)

private data class BillsComputed(
    val bills: List<BillItem> = emptyList(),
    val none: Boolean? = null,
    val creditAccounts: List<CreditAccount> = emptyList(),
    val bankAccounts: List<BankAccount> = emptyList(),
    val billers: List<Biller> = emptyList(),
    val people: List<Person> = emptyList(),
    val paymentBreakdown: List<PaymentBreakdownRow> = emptyList(),
    val paymentSubtotalBanks: Double = 0.0,
    val paymentSubtotalCredit: Double = 0.0,
    val annualPaymentBreakdown: List<PaymentBreakdownRow> = emptyList(),
    val annualPaymentSubtotalBanks: Double = 0.0,
    val annualPaymentSubtotalCredit: Double = 0.0,
    val totalMonthly: Double = 0.0,
    val categoryTotals: Map<BillGeneralCategory, Double> = emptyMap(),
    val totalAnnual: Double = 0.0,
    val annualCategoryTotals: Map<BillGeneralCategory, Double> = emptyMap(),
    val billsDueInNext7Days: List<BillItem> = emptyList(),
    val otherBillsByCategory: Map<BillGeneralCategory, List<BillItem>> = emptyMap(),
    val pastDueAutopayBills: List<BillItem> = emptyList(),
    val billCardById: Map<String, BillCardUiModel> = emptyMap(),
    val subscriptionGroups: List<SubscriptionSubcategoryGroup> = emptyList()
)

private data class BillsUiOverlay(
    val selectedGeneralCategory: BillGeneralCategory? = null,
    val showAddDialog: Boolean = false,
    val editingBill: Bill? = null,
    val dialogStatementEntries: List<StatementEntry> = emptyList(),
    val navigateToBillId: String? = null,
    val isSaving: Boolean = false,
    val message: String = "",
    val showPastDueAutopayDialog: Boolean = false,
    val showCreditLoanPaymentDialog: BillItem? = null
)

private fun mergeBillsState(computed: BillsComputed, ui: BillsUiOverlay): BillsState =
    BillsState(
        bills = computed.bills,
        none = computed.none,
        filteredBills = filterBills(computed.bills, ui.selectedGeneralCategory),
        creditAccounts = computed.creditAccounts,
        bankAccounts = computed.bankAccounts,
        billers = computed.billers,
        people = computed.people,
        paymentBreakdown = computed.paymentBreakdown,
        paymentSubtotalBanks = computed.paymentSubtotalBanks,
        paymentSubtotalCredit = computed.paymentSubtotalCredit,
        annualPaymentBreakdown = computed.annualPaymentBreakdown,
        annualPaymentSubtotalBanks = computed.annualPaymentSubtotalBanks,
        annualPaymentSubtotalCredit = computed.annualPaymentSubtotalCredit,
        selectedGeneralCategory = ui.selectedGeneralCategory,
        showAddDialog = ui.showAddDialog,
        editingBill = ui.editingBill,
        dialogStatementEntries = ui.dialogStatementEntries,
        navigateToBillId = ui.navigateToBillId,
        totalMonthly = computed.totalMonthly,
        categoryTotals = computed.categoryTotals,
        totalAnnual = computed.totalAnnual,
        annualCategoryTotals = computed.annualCategoryTotals,
        isSaving = ui.isSaving,
        message = ui.message,
        billsDueInNext7Days = computed.billsDueInNext7Days,
        otherBillsByCategory = computed.otherBillsByCategory,
        pastDueAutopayBills = computed.pastDueAutopayBills,
        showPastDueAutopayDialog = ui.showPastDueAutopayDialog,
        showCreditLoanPaymentDialog = ui.showCreditLoanPaymentDialog,
        billCardById = computed.billCardById,
        subscriptionGroups = computed.subscriptionGroups
    )

private fun buildBillsComputed(base: BillsRepoInputs, currentMonthAnchor: Long): BillsComputed {
    val (mergedBills, creditAccounts, bankAccounts, billers, people) = base
    val accountsById = creditAccounts.associateBy { it.id }
    val costBasisBills = mergedBills.filter { item ->
        if (item.bill.isCancelled) return@filter false
        if (item.bill.effectiveGeneralCategory != BillGeneralCategory.CREDIT_LOANS) return@filter true
        val linkedId = item.bill.linkedCreditAccountId
        if (!linkedId.isNullOrBlank()) {
            val account = accountsById[linkedId] ?: return@filter false
            return@filter account.currentBalance > 0.0
        }
        val billName = item.bill.name.trim()
        val matched = creditAccounts.firstOrNull { acc ->
            acc.currentBalance > 0.0 &&
                (acc.linkedBillId == item.bill.id || acc.name.equals(billName, ignoreCase = true))
        }
        matched != null
    }
    val visibleBills = costBasisBills.filter { item ->
        !(item.bill.effectiveGeneralCategory == BillGeneralCategory.UTILITIES &&
            item.bill.isPaidForCurrentCycle())
    }

    // What someone else pays stays out of the totals; the lists show each bill in full.
    val allBills = costBasisBills.map { it.bill.carried() }
    val monthlyTotal = allBills.sumOf { b -> b.dueAmountInMonth(currentMonthAnchor) }
    val categoryTotals = allBills.groupBy { it.effectiveGeneralCategory }
        .mapValues { (_, list) -> list.sumOf { b -> b.dueAmountInMonth(currentMonthAnchor) } }
    val annualTotal = allBills.sumOf { b -> b.dueAmountInYear(currentMonthAnchor) }
    val annualCategoryTotals = allBills.groupBy { it.effectiveGeneralCategory }
        .mapValues { (_, list) -> list.sumOf { b -> b.dueAmountInYear(currentMonthAnchor) } }

    val now = System.currentTimeMillis()
    val sevenDaysMs = 7L * 24 * 60 * 60 * 1000
    val cal = java.util.Calendar.getInstance().apply {
        set(java.util.Calendar.HOUR_OF_DAY, 0)
        set(java.util.Calendar.MINUTE, 0)
        set(java.util.Calendar.SECOND, 0)
        set(java.util.Calendar.MILLISECOND, 0)
    }
    val todayStart = cal.timeInMillis
    val todayEnd = todayStart + 86_400_000L - 1
    val dueIn7Days = visibleBills.filter { item ->
        if (item.bill.isPaidForCurrentCycle(now)) return@filter false
        if (item.bill.isCreditOrLoan() && item.bill.isPaidForCurrentCycle(now)) return@filter false
        if (item.bill.isPastDue()) return@filter true
        val nextDue = item.bill.nextDueDateMillis()
        val inWindow = nextDue != null && nextDue <= now + sevenDaysMs
        val dueToday = item.bill.lastDueDateMillis()?.let { it in todayStart..todayEnd } == true
        inWindow || dueToday
    }.sortedWith(
        compareBy<BillItem> { !it.bill.isCreditOrLoan() }
            .thenBy { it.bill.nextDueDateMillis() ?: Long.MAX_VALUE }
    )
    val dueIn7Ids = dueIn7Days.map { it.id }.toSet()
    val otherByCategory = visibleBills
        .filter { it.id !in dueIn7Ids }
        .groupBy { it.bill.effectiveGeneralCategory }
        .mapValues { (_, list) -> list.sortedWith(billDueSoonestComparator()) }

    val subscriptionGroups = otherByCategory[BillGeneralCategory.SUBSCRIPTION]
        .orEmpty()
        .groupBy { it.bill.effectiveSubcategory }
        .toList()
        .sortedBy { it.first.displayName }
        .map { (subcategory, subBills) ->
            val sorted = subBills.sortedWith(billDueSoonestComparator())
            SubscriptionSubcategoryGroup(
                subcategory = subcategory,
                bills = sorted,
                subtotal = sorted.sumOf { it.bill.carried().effectiveAmountDue() }
            )
        }
    val otherByCategoryExcludingSubscriptions = otherByCategory.filterKeys {
        it != BillGeneralCategory.SUBSCRIPTION
    }

    val pastDueAutopay = visibleBills.filter { item ->
        item.bill.autoPay && item.bill.isPastDue()
    }

    val bankTotals = mutableMapOf<String, Double>()
    val creditTotals = mutableMapOf<String, Double>()
    val annualBankTotals = mutableMapOf<String, Double>()
    val annualCreditTotals = mutableMapOf<String, Double>()
    costBasisBills.forEach { item ->
        val monthly = item.bill.carried().dueAmountInMonth(currentMonthAnchor)
        val annual = item.bill.carried().dueAmountInYear(currentMonthAnchor)
        item.bill.payFromBankAccountId?.let { id ->
            bankTotals[id] = (bankTotals[id] ?: 0.0) + monthly
            annualBankTotals[id] = (annualBankTotals[id] ?: 0.0) + annual
        }
        item.bill.payFromCreditAccountId?.let { id ->
            creditTotals[id] = (creditTotals[id] ?: 0.0) + monthly
            annualCreditTotals[id] = (annualCreditTotals[id] ?: 0.0) + annual
        }
    }
    val breakdown = buildList {
        bankAccounts.forEach { acc ->
            (bankTotals[acc.id] ?: 0.0).takeIf { it > 0 }?.let { total ->
                add(PaymentBreakdownRow(acc.id, acc.name, false, total))
            }
        }
        creditAccounts.forEach { acc ->
            (creditTotals[acc.id] ?: 0.0).takeIf { it > 0 }?.let { total ->
                add(PaymentBreakdownRow(acc.id, acc.name, true, total))
            }
        }
    }
    val annualBreakdown = buildList {
        bankAccounts.forEach { acc ->
            (annualBankTotals[acc.id] ?: 0.0).takeIf { it > 0 }?.let { total ->
                add(PaymentBreakdownRow(acc.id, acc.name, false, total))
            }
        }
        creditAccounts.forEach { acc ->
            (annualCreditTotals[acc.id] ?: 0.0).takeIf { it > 0 }?.let { total ->
                add(PaymentBreakdownRow(acc.id, acc.name, true, total))
            }
        }
    }

    val billCardById = visibleBills.associate { item ->
        item.id to buildBillCardUiModel(item, accountsById, now, people)
    }

    return BillsComputed(
        bills = visibleBills,
        none = mergedBills.isEmpty(),
        creditAccounts = creditAccounts,
        bankAccounts = bankAccounts,
        billers = billers,
        people = people,
        billCardById = billCardById,
        paymentBreakdown = breakdown,
        paymentSubtotalBanks = breakdown.filter { !it.isCredit }.sumOf { it.total },
        paymentSubtotalCredit = breakdown.filter { it.isCredit }.sumOf { it.total },
        annualPaymentBreakdown = annualBreakdown,
        annualPaymentSubtotalBanks = annualBreakdown.filter { !it.isCredit }.sumOf { it.total },
        annualPaymentSubtotalCredit = annualBreakdown.filter { it.isCredit }.sumOf { it.total },
        totalMonthly = monthlyTotal,
        categoryTotals = categoryTotals,
        totalAnnual = annualTotal,
        annualCategoryTotals = annualCategoryTotals,
        billsDueInNext7Days = dueIn7Days,
        otherBillsByCategory = otherByCategoryExcludingSubscriptions,
        pastDueAutopayBills = pastDueAutopay,
        subscriptionGroups = subscriptionGroups
    )
}

private fun filterBills(bills: List<BillItem>, generalCategory: BillGeneralCategory?): List<BillItem> =
    if (generalCategory == null) bills
    else bills
        .filter { it.bill.effectiveGeneralCategory == generalCategory }
        .sortedWith(billDueSoonestComparator())

private fun billDueSortKey(item: BillItem): Long {
    val bill = item.bill
    return if (bill.isPastDue()) {
        bill.lastDueDateMillis() ?: Long.MAX_VALUE
    } else {
        bill.nextDueDateMillis() ?: Long.MAX_VALUE
    }
}

private fun billDueSoonestComparator(): Comparator<BillItem> =
    compareBy<BillItem> { billDueSortKey(it) }
        .thenBy { it.bill.name.lowercase() }
