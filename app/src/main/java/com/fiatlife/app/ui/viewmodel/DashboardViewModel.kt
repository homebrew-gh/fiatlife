package com.fiatlife.app.ui.viewmodel

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.fiatlife.app.data.repository.BankAccountRepository
import com.fiatlife.app.data.repository.BillRepository
import com.fiatlife.app.data.repository.BitcoinWalletRepository
import com.fiatlife.app.data.repository.PhysicalCashRepository
import com.fiatlife.app.data.repository.BtcPriceRepository
import com.fiatlife.app.data.repository.BudgetRepository
import com.fiatlife.app.data.repository.CreditAccountRepository
import com.fiatlife.app.data.repository.GoalRepository
import com.fiatlife.app.data.repository.SalaryRepository
import com.fiatlife.app.data.repository.stateWhileSubscribed
import com.fiatlife.app.data.server.BankCopy
import com.fiatlife.app.data.server.BankFeed
import com.fiatlife.app.data.server.HouseholdView
import com.fiatlife.app.data.server.RecordTypes.BANK_ACCOUNT
import com.fiatlife.app.data.server.RecordTypes.BILL
import com.fiatlife.app.data.server.RecordTypes.BTC_WALLET
import com.fiatlife.app.data.server.RecordTypes.CASH_HOLDING
import com.fiatlife.app.data.server.RecordTypes.CREDIT_ACCOUNT
import com.fiatlife.app.data.server.RecordTypes.GOAL
import com.fiatlife.app.data.server.Wanted
import com.fiatlife.app.domain.model.*
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.*
import kotlinx.coroutines.launch
import java.time.Instant
import java.time.YearMonth
import java.time.ZoneId
import javax.inject.Inject

data class DashboardState(
    val takeHomePay: Double = 0.0,
    /** Part of [takeHomePay] that other people in the household bring in. */
    val othersTakeHome: Double = 0.0,
    /** False while another person's figures are shown. */
    val mine: Boolean = true,
    val monthlyBills: Double = 0.0,
    /** Unpaid bills that are past due, less those a transaction looks to have paid. */
    val pastDue: List<PastDueRow> = emptyList(),
    /** Transactions that look like a bill's payment. */
    val looksPaid: List<Txn> = emptyList(),
    /** Payments that came to another price than their bill's, with the bill's name. */
    val newPrices: List<Pair<String, Txn>> = emptyList(),
    /** Transactions without a category, of this month and last. */
    val unsorted: Int = 0,
    /** Null until bank transactions come in. */
    val pace: SpendingPace? = null,
    val housingMonthly: Double = 0.0,
    val mortgageAccountId: String? = null,
    val missingPaycheckCount: Int = 0,
    val goalCount: Int = 0,
    val monthlyDisposable: Double = 0.0,
    val monthlyTakeHomeSource: MonthlyTakeHomeSource = MonthlyTakeHomeSource.ESTIMATED,
    val monthlyLoggedPaycheckCount: Int = 0,
    val hasSalary: Boolean = false,
    val hasData: Boolean = false,
    val primaryGoal: FinancialGoal? = null,
    val upcomingBills: List<UpcomingBillRow> = emptyList(),
    val budgetUnbudgeted: Double = 0.0,
    val hasBudgetTargets: Boolean = false,
    val totalDebt: Double = 0.0,
    val debtFreeDateMs: Long? = null,
    val debtPayoffFeasible: Boolean = true,
    val debtAccountCount: Int = 0,
    val netWorth: Double = 0.0,
    val netWorthCash: Double = 0.0,
    /** Bank balances or bitcoin wallets are on file (debt alone isn't a net worth). */
    val hasNetWorthData: Boolean = false,
)

data class PastDueRow(val id: String, val name: String, val amount: Double, val dueMs: Long?)

/** Everyday spending added up day by day: this month's until today, and all of last month's. */
data class SpendingPace(val month: YearMonth, val soFar: List<Double>, val before: List<Double>, val unsorted: Int) {
    val spent: Double get() = soFar.lastOrNull() ?: 0.0
    /** How far ahead of last month on the same day. */
    val gap: Double get() = spent - before[minOf(soFar.size, before.size) - 1]
}

data class UpcomingBillRow(
    val id: String,
    val name: String,
    val subcategoryName: String,
    val dueDateText: String,
    val isPastDue: Boolean,
    val amountDue: Double
)

@HiltViewModel
class DashboardViewModel @Inject constructor(
    private val salaryRepository: SalaryRepository,
    private val billRepository: BillRepository,
    private val goalRepository: GoalRepository,
    private val creditAccountRepository: CreditAccountRepository,
    private val budgetRepository: BudgetRepository,
    private val bankAccountRepository: BankAccountRepository,
    private val bitcoinWalletRepository: BitcoinWalletRepository,
    private val physicalCashRepository: PhysicalCashRepository,
    private val btcPriceRepository: BtcPriceRepository,
    private val view: HouseholdView,
    private val bank: BankFeed
) : ViewModel() {

    private val monthAnchor = MutableStateFlow(System.currentTimeMillis())

    val state: StateFlow<DashboardState> = run {
        MonthAnchor.startUpdates(viewModelScope, monthAnchor)
        val baseFlow = combine(
            combine(salaryRepository.getEveryonesPay(), view.person, view.people, ::Triple),
            combine(billRepository.getAllBills(), view.shown(BILL, billRepository.getAllBills()) { it.id }, ::Pair),
            view.shown(GOAL, goalRepository.getAllGoals()) { it.id },
            combine(creditAccountRepository.getAllCreditAccounts(), view.shown(CREDIT_ACCOUNT, creditAccountRepository.getAllCreditAccounts()) { it.id }, ::Pair),
            budgetRepository.getBudgetConfig()
        ) { (pay, person, people), (allBills, bills), goals, (allCredit, credit), budget ->
            DashboardInputs(pay, person ?: view.me, person == null, person == null || person == view.me, people.map { it.id to it.name }, allBills, bills, goals, allCredit, credit, budget)
        }
        val netWorthFlow = combine(
            view.shown(BANK_ACCOUNT, bankAccountRepository.getAllBankAccounts()) { it.id },
            view.shown(BTC_WALLET, bitcoinWalletRepository.getAllWallets()) { it.id },
            view.shown(CASH_HOLDING, physicalCashRepository.getAll()) { it.id },
            btcPriceRepository.price
        ) { bank, wallets, physical, price ->
            NetWorthInputs(bank, wallets, physical, price?.usd)
        }

        val bankFlow = combine(bank.copy, view.shownTransactions(bank.copy.map { it?.transactions.orEmpty() }), ::Pair)

        combine(baseFlow, netWorthFlow, bankFlow, monthAnchor) { data, holdings, (purchases, shown), currentMonthAnchor ->
            val netWorth = computeNetWorth(
                holdings.bank,
                holdings.wallets,
                holdings.usdPerBtc,
                data.credit,
                holdings.physical
            )
            buildDashboardState(data, purchases, shown, currentMonthAnchor).copy(
                netWorth = netWorth.total,
                netWorthCash = netWorth.cash,
                hasNetWorthData = holdings.bank.any { it.balance != null } ||
                    holdings.wallets.isNotEmpty() ||
                    holdings.physical.isNotEmpty()
            )
        }
            .flowOn(Dispatchers.Default)
            .distinctUntilChanged()
            .stateWhileSubscribed(viewModelScope, DashboardState())
    }

    /** Spending opens on what needs a look, or on one transaction of it. */
    fun lookAt(transaction: String? = null) { bank.wanted.value = Wanted(transaction) }
}

private data class NetWorthInputs(
    val bank: List<BankAccount>,
    val wallets: List<BitcoinWallet>,
    val physical: List<PhysicalCash>,
    val usdPerBtc: Double?
)

private data class DashboardInputs(
    /** Everyone's pay who shares it, by user id. */
    val pay: Map<String, SalaryConfig>,
    /** Whose paychecks the page details: the chosen person's, or the signed-in person's in the combined view. */
    val who: String,
    val combined: Boolean,
    val mine: Boolean,
    val people: List<Pair<String, String>>,
    val allBills: List<Bill>,
    val bills: List<Bill>,
    val goals: List<FinancialGoal>,
    /** A bill may be for someone else's account: its amount comes from the account either way. */
    val allCredit: List<CreditAccount>,
    val credit: List<CreditAccount>,
    val budget: BudgetConfig?
)

private fun buildDashboardState(
    inputs: DashboardInputs,
    purchases: BankCopy?,
    transactions: List<Txn>,
    currentMonthAnchor: Long
): DashboardState {
    val creditAccounts = inputs.allCredit
    val goals = inputs.goals
    val salary = inputs.pay[inputs.who]
    val accountsById = creditAccounts.associateBy { it.id }
    val allBills = inputs.bills.filterNot { it.isCancelled }
    val visibleBills = allBills.filterNot { bill ->
        bill.effectiveGeneralCategory == BillGeneralCategory.UTILITIES &&
            bill.isPaidForCurrentCycle()
    }
    val monthlyBills = allBills.sumOf { b -> b.carried().dueAmountInMonth(currentMonthAnchor) }
    val now = System.currentTimeMillis()
    val fourteenDaysFromNow = now + 14L * 24 * 60 * 60 * 1000
    val looksPaid = transactions.filter { it.suggestedBillId != null }
    val pastDue = visibleBills.filter {
        it.effectiveGeneralCategory != BillGeneralCategory.CREDIT_LOANS &&
            !it.isPaidForCurrentCycle() &&
            it.isPastDue() &&
            looksPaid.none { t -> t.suggestedBillId == it.id }
    }.sortedBy { it.lastDueDateMillis() ?: 0L }
    fun linkedCreditBalance(bill: Bill): Double {
        if (!bill.isCreditOrLoan()) return 0.0
        bill.linkedCreditAccountId?.let { id -> return accountsById[id]?.currentBalance ?: 0.0 }
        val matched = creditAccounts.firstOrNull { acc ->
            acc.linkedBillId == bill.id || acc.name.equals(bill.name, ignoreCase = true)
        }
        return matched?.currentBalance ?: 0.0
    }

    fun linkedAmountDue(bill: Bill): Double {
        bill.linkedCreditAccountId?.let { id ->
            accountsById[id]?.let { return it.effectiveAmountDue() }
        }
        val matched = creditAccounts.firstOrNull { acc ->
            acc.linkedBillId == bill.id || acc.name.equals(bill.name, ignoreCase = true)
        }
        return matched?.effectiveAmountDue() ?: bill.effectiveAmountDue()
    }

    val monthlyProjection = salary?.let {
        SalarySummary.computeMonthlyTakeHome(it, currentMonthAnchor)
    }
    val othersTakeHome = if (inputs.combined) householdTakeHome((inputs.pay - inputs.who).values, currentMonthAnchor) else 0.0
    val monthlyTakeHome = (monthlyProjection?.totalTakeHome ?: 0.0) + othersTakeHome
    val monthlyDisposable = monthlyTakeHome - monthlyBills
    val year = java.util.Calendar.getInstance().apply { timeInMillis = now }
        .get(java.util.Calendar.YEAR)
    val missingPaycheckCount = salary?.takeIf { inputs.mine }?.let {
        SalarySummary.missingPaydaysForYear(it, year, now).size
    } ?: 0
    val mortgage = inputs.credit.firstOrNull { it.type == CreditAccountType.MORTGAGE }

    // The household has one budget, whoever's figures the rest of the page shows.
    val budgetSummary = computeBudgetSummary(
        config = rollBudgetPeriod(inputs.budget ?: defaultBudgetConfig(currentMonthAnchor)),
        billCategoryTotals = billCategoryTotals(inputs.allBills, currentMonthAnchor),
        takeHome = householdTakeHome(inputs.pay.values, currentMonthAnchor),
        people = inputs.people,
        bank = purchases?.spent(currentBudgetPeriodMonth(currentMonthAnchor)).orEmpty()
    )
    val payoff = summarizeDebtPayoff(inputs.credit)
    val totalDebt = inputs.credit.sumOf { it.currentBalance }

    return DashboardState(
        takeHomePay = monthlyTakeHome,
        othersTakeHome = othersTakeHome,
        mine = inputs.mine,
        monthlyBills = monthlyBills,
        monthlyTakeHomeSource = monthlyProjection?.source ?: MonthlyTakeHomeSource.ESTIMATED,
        monthlyLoggedPaycheckCount = monthlyProjection?.loggedPaycheckCount ?: 0,
        pastDue = pastDue.map { PastDueRow(it.id, it.name, linkedAmountDue(it), it.lastDueDateMillis()) },
        looksPaid = looksPaid,
        newPrices = transactions.filter { it.oldPrice != null }.map { t -> (allBills.firstOrNull { it.id == t.billId }?.name ?: t.name) to t },
        unsorted = transactions.count { it.category == null && it.suggestedBillId == null },
        pace = if (purchases?.hasAny == true) spendingSoFar(transactions, now) else null,
        housingMonthly = inputs.credit.sumOf { it.housingPitiMonthly() },
        mortgageAccountId = mortgage?.id,
        missingPaycheckCount = missingPaycheckCount,
        goalCount = goals.size,
        monthlyDisposable = monthlyDisposable,
        hasSalary = salary != null || othersTakeHome > 0.0,
        hasData = inputs.pay.isNotEmpty() || inputs.allBills.isNotEmpty() || goals.isNotEmpty(),
        primaryGoal = pickPrimaryGoal(goals),
        upcomingBills = buildUpcomingBillRows(
            visibleBills = visibleBills,
            dueSoonUntil = fourteenDaysFromNow,
            linkedCreditBalance = ::linkedCreditBalance,
            linkedAmountDue = ::linkedAmountDue
        ),
        budgetUnbudgeted = budgetSummary.unbudgeted,
        hasBudgetTargets = budgetSummary.totalTarget > 0.0,
        totalDebt = totalDebt,
        debtFreeDateMs = payoff.debtFreeDateMillis,
        debtPayoffFeasible = payoff.allFeasible,
        debtAccountCount = inputs.credit.size,
    )
}

private fun spendingSoFar(transactions: List<Txn>, now: Long): SpendingPace {
    val today = Instant.ofEpochMilli(now).atZone(ZoneId.systemDefault()).toLocalDate()
    val month = YearMonth.from(today)
    return SpendingPace(
        month = month,
        soFar = spendingPace(transactions, month).take(today.dayOfMonth),
        before = spendingPace(transactions, month.minusMonths(1)),
        unsorted = transactions.count { it.category == null && it.date.startsWith("$month-") }
    )
}

private fun pickPrimaryGoal(goals: List<FinancialGoal>): FinancialGoal? {
    val incomplete = goals.filter { !it.isComplete }
    if (incomplete.isEmpty()) return null
    val withDates = incomplete.filter { goal -> (goal.targetDate ?: 0L) > 0L }
    if (withDates.isNotEmpty()) {
        return withDates.minBy { it.targetDate ?: Long.MAX_VALUE }
    }
    return incomplete.minBy { it.progressPercent }
}

private val upcomingBillDateFormat = ThreadLocal.withInitial {
    java.text.SimpleDateFormat("EEE, MMM d", java.util.Locale.getDefault())
}

private fun buildUpcomingBillRows(
    visibleBills: List<Bill>,
    dueSoonUntil: Long,
    linkedCreditBalance: (Bill) -> Double,
    linkedAmountDue: (Bill) -> Double
): List<UpcomingBillRow> {
    return visibleBills
        .filter { bill ->
            val nextDue = bill.nextDueDateMillis()
            val withinWindow = bill.isPastDue() ||
                (nextDue != null && nextDue <= dueSoonUntil)
            if (!withinWindow) return@filter false
            if (bill.isCreditOrLoan()) {
                linkedCreditBalance(bill) > 0.0 && !bill.isPaidForCurrentCycle()
            } else {
                !bill.isPaidForCurrentCycle()
            }
        }
        .sortedWith(
            compareBy<Bill> { !it.isPastDue() }
                .thenBy { bill ->
                    if (bill.isPastDue()) bill.lastDueDateMillis() ?: 0L
                    else bill.nextDueDateMillis() ?: Long.MAX_VALUE
                }
        )
        .take(5)
        .map { bill ->
            val isPastDue = bill.isPastDue()
            val dueMillis = if (isPastDue) bill.lastDueDateMillis() else bill.nextDueDateMillis()
            val formatted = dueMillis?.let { upcomingBillDateFormat.get().format(java.util.Date(it)) }.orEmpty()
            val dueDateText = when {
                formatted.isEmpty() -> ""
                isPastDue -> "$formatted (Overdue)"
                else -> formatted
            }
            UpcomingBillRow(
                id = bill.id,
                name = bill.name,
                subcategoryName = bill.effectiveSubcategory.displayName,
                dueDateText = dueDateText,
                isPastDue = isPastDue,
                amountDue = linkedAmountDue(bill)
            )
        }
}

