package com.fiatlife.app.domain.model

import kotlinx.serialization.Serializable
import java.util.Calendar

/**
 * Monthly budget model — the Android counterpart of the web `BudgetConfig`.
 *
 * A budget is a single config record: one for the household. It holds a
 * monthly target per spending category plus, for categories that aren't backed by recurring
 * bills, a manually-entered "spent so far this month" figure.
 *
 * Actuals are hybrid:
 *  - [BudgetCategoryKind.BILL] categories pull their actual from existing bill
 *    data (sum of monthly-equivalent amounts per [BillGeneralCategory]).
 *  - [BudgetCategoryKind.VARIABLE] categories use the user-entered [CategoryBudget.manualSpent], plus
 *    this month's bank transactions where the server has them (`manualSpent` is then for cash).
 *
 * `manualSpent` resets at the start of each calendar month (see
 * [rollBudgetPeriod]); targets persist month to month.
 */

@Serializable
enum class BudgetCategoryKind { BILL, VARIABLE }

@Serializable
data class CategoryBudget(
    /** [BillGeneralCategory] name for BILL kind; a variable category key otherwise. */
    val key: String = "",
    val kind: BudgetCategoryKind = BudgetCategoryKind.VARIABLE,
    /** Monthly budget target in dollars. */
    val target: Double = 0.0,
    /** Manually-entered spend so far this month (variable categories only). */
    val manualSpent: Double = 0.0
)

@Serializable
data class BudgetConfig(
    val id: String = "",
    /** Calendar month the [CategoryBudget.manualSpent] figures apply to, as "YYYY-MM". */
    val periodMonth: String = "",
    val categoryBudgets: List<CategoryBudget> = emptyList(),
    val updatedAt: Long = 0L
)

/** A variable spending category — the "general purchases" that aren't bills. */
data class VariableBudgetCategory(val key: String, val label: String)

val VARIABLE_BUDGET_CATEGORIES: List<VariableBudgetCategory> = listOf(
    VariableBudgetCategory("GROCERIES", "Groceries"),
    VariableBudgetCategory("DINING", "Dining Out"),
    VariableBudgetCategory("TRANSPORTATION", "Transportation/Fuel"),
    VariableBudgetCategory("ENTERTAINMENT", "Entertainment"),
    VariableBudgetCategory("SHOPPING", "Shopping"),
    VariableBudgetCategory("PERSONAL_CARE", "Personal Care"),
    VariableBudgetCategory("SAVINGS", "Saving / Investment"),
    VariableBudgetCategory("MISC", "Miscellaneous")
)

/** Manual-entry category key for money set aside as savings/investments. */
const val SAVINGS_CATEGORY_KEY = "SAVINGS"

/**
 * Bill-kind categories that always show a budget row even with no bills and no
 * target yet, so users can plan for them. Utilities often vary month to month
 * and users want to budget for them up front.
 */
private val ALWAYS_SHOWN_BILL_CATEGORIES: Set<String> = setOf("UTILITIES")

/** This month's take-home of everyone who shares theirs. Mirrors web `householdTakeHome`. */
fun householdTakeHome(pays: Collection<SalaryConfig>, monthAnchor: Long): Double =
    pays.sumOf { SalarySummary.computeMonthlyTakeHome(it, monthAnchor).totalTakeHome }

/** What each kind of bill costs the household this month. Mirrors web `useHouseholdBudget`. */
fun billCategoryTotals(bills: List<Bill>, monthAnchor: Long): Map<BillGeneralCategory, Double> =
    bills.filterNot { it.isCancelled }.groupBy { it.effectiveGeneralCategory }
        .mapValues { (_, list) -> list.sumOf { it.carried().dueAmountInMonth(monthAnchor) } }

/** The line for one member's own spending money. */
fun personalBudgetKey(userId: String): String = "PERSONAL_SPENDING:$userId"

fun variableBudgetCategoryLabel(key: String): String =
    VARIABLE_BUDGET_CATEGORIES.firstOrNull { it.key == key }?.label ?: key

/** Current calendar month as "YYYY-MM" in local time. */
fun currentBudgetPeriodMonth(now: Long = System.currentTimeMillis()): String {
    val cal = Calendar.getInstance().apply { timeInMillis = now }
    val year = cal.get(Calendar.YEAR)
    val month = cal.get(Calendar.MONTH) + 1
    return "%04d-%02d".format(year, month)
}

fun defaultBudgetConfig(now: Long = System.currentTimeMillis()): BudgetConfig =
    BudgetConfig(periodMonth = currentBudgetPeriodMonth(now))

/**
 * Roll the budget into the current month if stale: targets carry over, manual
 * spend resets to 0. Returns the same object when no change is needed.
 */
fun rollBudgetPeriod(config: BudgetConfig, now: Long = System.currentTimeMillis()): BudgetConfig {
    val period = currentBudgetPeriodMonth(now)
    if (config.periodMonth == period) return config
    return config.copy(
        periodMonth = period,
        categoryBudgets = config.categoryBudgets.map { it.copy(manualSpent = 0.0) }
    )
}

fun getCategoryBudget(config: BudgetConfig, key: String): CategoryBudget? =
    config.categoryBudgets.firstOrNull { it.key == key }

private fun sanitizeAmount(value: Double): Double = if (value.isFinite() && value > 0) value else 0.0

/** Immutably upsert a single category's target/spent. */
fun setCategoryBudget(
    config: BudgetConfig,
    key: String,
    kind: BudgetCategoryKind,
    target: Double? = null,
    manualSpent: Double? = null
): BudgetConfig {
    val existing = getCategoryBudget(config, key)
    val next = CategoryBudget(
        key = key,
        kind = kind,
        target = sanitizeAmount(target ?: existing?.target ?: 0.0),
        manualSpent = if (kind == BudgetCategoryKind.VARIABLE) {
            sanitizeAmount(manualSpent ?: existing?.manualSpent ?: 0.0)
        } else 0.0
    )
    val others = config.categoryBudgets.filterNot { it.key == key }
    return config.copy(categoryBudgets = others + next)
}

/**
 * [now]'s edits since [was], put onto [base] (what the household has now). Amounts spent add up; a
 * target that both people set keeps the last. Mirrors web `mergeBudget`.
 */
fun mergeBudget(base: BudgetConfig, was: BudgetConfig, now: BudgetConfig, month: String = currentBudgetPeriodMonth()): BudgetConfig {
    fun upTo(c: BudgetConfig, m: String) =
        if (c.periodMonth < m) c.copy(periodMonth = m, categoryBudgets = c.categoryBudgets.map { it.copy(manualSpent = 0.0) }) else c
    var out = upTo(base, maxOf(now.periodMonth, month))
    val before = upTo(was, now.periodMonth)
    for (line in now.categoryBudgets) {
        val old = getCategoryBudget(before, line.key)
        val added = line.manualSpent - (old?.manualSpent ?: 0.0)
        val target = line.target != (old?.target ?: 0.0)
        if (!target && added == 0.0) continue
        val spent = (getCategoryBudget(out, line.key)?.manualSpent ?: 0.0) + added
        out = setCategoryBudget(
            out, line.key, line.kind,
            target = if (target) line.target else null,
            manualSpent = if (added != 0.0) (Math.round(spent * 100) / 100.0).coerceAtLeast(0.0) else null
        )
    }
    return out
}

data class BudgetRow(
    val key: String,
    val label: String,
    val kind: BudgetCategoryKind,
    val target: Double,
    /** BILL: derived from bills. VARIABLE: manualSpent, and what the bank reported. */
    val actual: Double,
    /** The part of [actual] typed in by hand (variable-kind). */
    val manual: Double = 0.0,
    /** What bank transactions came to this month. For bills it is part of [actual], not on top of it. */
    val bank: Double = 0.0,
    /** Pay sent straight there (Saving / Investment only). Part of [actual]. */
    val pay: Double = 0.0
) {
    val remaining: Double get() = target - actual
    /** 0–100+, where >100 means over budget. */
    val percentUsed: Double
        get() = when {
            target > 0 -> actual / target * 100.0
            actual > 0 -> 100.0
            else -> 0.0
        }
}

data class BudgetSummary(
    val billRows: List<BudgetRow> = emptyList(),
    val variableRows: List<BudgetRow> = emptyList(),
    /** Each person's own spending money, where more than one person shares the budget. */
    val personalRows: List<BudgetRow> = emptyList(),
    val totalTarget: Double = 0.0,
    val totalActual: Double = 0.0,
    val totalBillActual: Double = 0.0,
    val totalVariableActual: Double = 0.0,
    val takeHome: Double = 0.0
) {
    /** take-home minus everything budgeted (targets). */
    val unbudgeted: Double get() = takeHome - totalTarget
    /** take-home minus everything actually spent/committed. */
    val remaining: Double get() = takeHome - totalActual
}

/**
 * Build the displayed budget. Bill rows are shown for every general category
 * that has a target set or has bills; variable rows are always shown.
 */
fun computeBudgetSummary(
    config: BudgetConfig,
    billCategoryTotals: Map<BillGeneralCategory, Double>,
    takeHome: Double,
    /** Everyone in the household: user id to name. */
    people: List<Pair<String, String>> = emptyList(),
    /** This month's bank transactions by category. */
    bank: Map<String, Double> = emptyMap(),
    /** This month's pay sent straight to savings, investments and bitcoin. */
    savedFromPay: Double = 0.0
): BudgetSummary {
    fun spent(key: String) = bank[key] ?: 0.0
    // Cents, so sums stay exact.
    fun together(manual: Double, key: String) = Math.round((manual + spent(key)) * 100) / 100.0
    val billRows = BillGeneralCategory.entries.mapNotNull { cat ->
        val billActual = billCategoryTotals[cat] ?: 0.0
        val target = getCategoryBudget(config, cat.name)?.target ?: 0.0
        if (billActual <= 0.0 && target <= 0.0 && spent(cat.name) <= 0.0 && cat.name !in ALWAYS_SHOWN_BILL_CATEGORIES) {
            return@mapNotNull null
        }
        BudgetRow(
            key = cat.name,
            label = cat.displayName,
            kind = BudgetCategoryKind.BILL,
            target = target,
            actual = billActual,
            bank = spent(cat.name)
        )
    }

    val variableRows = VARIABLE_BUDGET_CATEGORIES.map { (key, label) ->
        val entry = getCategoryBudget(config, key)
        val pay = if (key == SAVINGS_CATEGORY_KEY) savedFromPay else 0.0
        BudgetRow(
            key = key,
            label = label,
            kind = BudgetCategoryKind.VARIABLE,
            target = entry?.target ?: 0.0,
            actual = Math.round((together(entry?.manualSpent ?: 0.0, key) + pay) * 100) / 100.0,
            manual = entry?.manualSpent ?: 0.0,
            bank = spent(key),
            pay = pay
        )
    }

    val personalRows = people.mapNotNull { (id, name) ->
        val entry = getCategoryBudget(config, personalBudgetKey(id))
        if (people.size < 2 && entry == null) return@mapNotNull null
        BudgetRow(
            key = personalBudgetKey(id),
            label = "$name's personal spending",
            kind = BudgetCategoryKind.VARIABLE,
            target = entry?.target ?: 0.0,
            actual = together(entry?.manualSpent ?: 0.0, personalBudgetKey(id)),
            manual = entry?.manualSpent ?: 0.0,
            bank = spent(personalBudgetKey(id))
        )
    }
    val spendingRows = variableRows + personalRows

    val totalBillActual = billRows.sumOf { it.actual }
    val totalVariableActual = spendingRows.sumOf { it.actual }
    val totalTarget = billRows.sumOf { it.target } + spendingRows.sumOf { it.target }

    return BudgetSummary(
        billRows = billRows,
        variableRows = variableRows,
        personalRows = personalRows,
        totalTarget = totalTarget,
        totalActual = totalBillActual + totalVariableActual,
        totalBillActual = totalBillActual,
        totalVariableActual = totalVariableActual,
        takeHome = takeHome
    )
}

/** A single category slice for the budget breakdown chart. */
data class BudgetBreakdownSlice(
    val key: String,
    val label: String,
    val kind: BudgetCategoryKind,
    val value: Double
)

enum class BudgetMetric { ACTUAL, TARGET }

/**
 * Flatten the summary into one list of per-category slices for a chart,
 * filtered to positive values and sorted largest-first.
 */
fun budgetBreakdown(summary: BudgetSummary, metric: BudgetMetric): List<BudgetBreakdownSlice> =
    (summary.billRows + summary.variableRows + summary.personalRows)
        .map { row ->
            BudgetBreakdownSlice(
                key = row.key,
                label = row.label,
                kind = row.kind,
                value = if (metric == BudgetMetric.ACTUAL) row.actual else row.target
            )
        }
        .filter { it.value > 0.0 }
        .sortedByDescending { it.value }

/** Money put toward the Saving/Investment category this month. */
fun savingsAmount(summary: BudgetSummary): Double =
    summary.variableRows.firstOrNull { it.key == SAVINGS_CATEGORY_KEY }?.actual ?: 0.0

/** Savings as a share of take-home pay, 0–1 (0 when take-home is unknown). */
fun savingsRate(summary: BudgetSummary): Double {
    if (summary.takeHome <= 0.0) return 0.0
    return savingsAmount(summary) / summary.takeHome
}
