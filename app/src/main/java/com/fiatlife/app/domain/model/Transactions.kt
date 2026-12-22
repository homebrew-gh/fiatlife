package com.fiatlife.app.domain.model

import kotlinx.serialization.Serializable
import java.time.LocalDate
import java.time.YearMonth

/*
 * Bank transactions and their categories, as the server's SimpleFIN sync leaves them (SCHEMA §2.18).
 * Mirrors web `lib/transactions.ts`.
 */

/** Part of a split transaction. */
@Serializable
data class TxnPart(val category: String, val amount: Double)

@Serializable
data class Txn(
    val id: String,
    val accountId: String,
    val accountName: String = "",
    /** `YYYY-MM-DD`. */
    val date: String,
    val pending: Boolean = false,
    /** Negative is money out. */
    val amount: Double,
    /** What to call it: the bank's payee, or its description. */
    val name: String,
    val description: String = "",
    val merchant: String = "",
    val category: String? = null,
    /** Who chose the category: `person`, `rule`, `agent` or `match`. */
    val source: String? = null,
    val splits: List<TxnPart>? = null,
    val billId: String? = null,
    val suggestedBillId: String? = null,
    val suggestedBillName: String? = null
) {
    /** Whether someone has to look at it: no category, or a bill it may have paid. */
    val needsLook: Boolean get() = category == null || suggestedBillId != null

    /** What it adds to each category: a purchase counts up, a refund down. */
    fun parts(): List<TxnPart> = when {
        splits != null -> splits.map { it.copy(amount = if (amount < 0) it.amount else -it.amount) }
        category != null -> listOf(TxnPart(category, -amount))
        else -> emptyList()
    }
}

/** What a month's transactions came to, by category. */
@Serializable
data class SpendingMonth(val month: String, val income: Double = 0.0, val unsorted: Int = 0, val categories: Map<String, Double> = emptyMap())

const val INCOME_CATEGORY = "INCOME"
const val TRANSFER_CATEGORY = "TRANSFER"
const val HIDDEN_CATEGORY = "HIDDEN"
const val SPLIT_CATEGORY = "SPLIT"

data class CategoryGroup(val label: String, val items: List<Pair<String, String>>)

/** Every category a transaction can have, as a person picks from them. The first group is the everyday ones. */
fun categoryGroups(people: List<Pair<String, String>>): List<CategoryGroup> = listOf(
    CategoryGroup(
        "Spending",
        VARIABLE_BUDGET_CATEGORIES.map { it.key to it.label } +
            if (people.size > 1) people.map { (id, name) -> personalBudgetKey(id) to "$name's personal spending" } else emptyList()
    ),
    CategoryGroup("Bills", BillGeneralCategory.entries.map { it.name to "${it.displayName} bills" }),
    CategoryGroup("Not spending", listOf(INCOME_CATEGORY to "Income", TRANSFER_CATEGORY to "Transfer or card payment", HIDDEN_CATEGORY to "Left out"))
)

fun categoryNames(people: List<Pair<String, String>>): Map<String, String> =
    categoryGroups(people).flatMap { it.items }.toMap() + (SPLIT_CATEGORY to "Split")

private val MANY_PAYEES = Regex("^(check|zelle|venmo|cash app|paypal|atm|withdrawal|deposit|transfer|online|ach)\\b")

/** Whether one rule for this merchant would sort many different payees alike. */
fun coversManyPayees(merchant: String): Boolean = MANY_PAYEES.containsMatchIn(merchant)

/**
 * Everyday spending of [month] added up day by day: the budget's variable lines without saving.
 * One value for each of its days.
 */
fun spendingPace(list: List<Txn>, month: YearMonth): List<Double> {
    fun counts(c: String) = c != SAVINGS_CATEGORY_KEY && (VARIABLE_BUDGET_CATEGORIES.any { it.key == c } || c.startsWith("PERSONAL_SPENDING:"))
    val cents = LongArray(month.lengthOfMonth())
    for (t in list) {
        if (!t.date.startsWith("$month-")) continue
        val day = t.date.substring(8).toIntOrNull()?.takeIf { it in 1..cents.size } ?: continue
        for (p in t.parts()) if (counts(p.category)) cents[day - 1] += Math.round(p.amount * 100)
    }
    return cents.runningReduce { a, b -> a + b }.map { it / 100.0 }
}

/** The next one to sort after [id], going round the list once. Others from the same merchant are skipped. */
fun nextToLookAt(list: List<Txn>, id: String): Txn? {
    val at = list.indexOfFirst { it.id == id }
    val merchant = list.getOrNull(at)?.merchant
    return (list.drop(at + 1) + list.take(at.coerceAtLeast(0))).firstOrNull { it.needsLook && it.merchant != merchant }
}

/** Newest day first, as the server sends them. */
fun byDay(list: List<Txn>): List<Pair<LocalDate, List<Txn>>> =
    list.groupBy { it.date }.mapNotNull { (d, ts) -> runCatching { LocalDate.parse(d) }.getOrNull()?.let { it to ts } }.sortedByDescending { it.first }

/** What's left of a split, in cents: 0 when its parts add up. */
fun centsLeft(total: Double, parts: List<Double?>): Long = Math.round(Math.abs(total) * 100) - parts.sumOf { Math.round((it ?: 0.0) * 100) }
