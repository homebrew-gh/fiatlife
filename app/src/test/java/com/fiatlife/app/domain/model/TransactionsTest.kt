package com.fiatlife.app.domain.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.LocalDate
import java.time.YearMonth

/** The same cases as web `tests/transactions.test.ts`, where both apps work the figures out themselves. */
class TransactionsTest {
    private fun txn(id: String, date: String, amount: Double, category: String? = null, merchant: String = id) =
        Txn(id = id, accountId = "a", date = date, amount = amount, name = id, merchant = merchant, category = category)

    @Test fun `a purchase counts up, a refund down, and a split counts by its parts`() {
        assertEquals(listOf(TxnPart("GROCERIES", 20.0)), txn("a", "2026-12-01", -20.0, "GROCERIES").parts())
        assertEquals(listOf(TxnPart("GROCERIES", -5.0)), txn("a", "2026-12-01", 5.0, "GROCERIES").parts())
        assertTrue(txn("a", "2026-12-01", -20.0).parts().isEmpty())
        val parts = listOf(TxnPart("GROCERIES", 12.0), TxnPart("SHOPPING", 8.0))
        assertEquals(parts, txn("a", "2026-12-01", -20.0, SPLIT_CATEGORY).copy(splits = parts).parts())
    }

    @Test fun `the month's pace leaves out bills, saving, income and other months`() {
        val pace = spendingPace(
            listOf(
                txn("a", "2026-11-02", -10.10, "GROCERIES"), txn("b", "2026-11-02", -0.20, "DINING"), txn("c", "2026-11-04", 5.0, "GROCERIES"),
                txn("d", "2026-11-03", -90.0, "UTILITIES"), txn("e", "2026-11-03", -50.0, "SAVINGS"), txn("f", "2026-11-03", 900.0, INCOME_CATEGORY),
                txn("g", "2026-11-05", -7.0, personalBudgetKey("me")), txn("h", "2026-10-02", -99.0, "GROCERIES"), txn("i", "2026-11-05", -3.0)
            ),
            YearMonth.of(2026, 11)
        )
        assertEquals(30, pace.size)
        assertEquals(listOf(0.0, 10.3, 10.3, 5.3, 12.3), pace.take(5))
        assertEquals(12.3, pace.last(), 0.0)
    }

    @Test fun `the next one to sort skips the same merchant and goes round once`() {
        val list = listOf(txn("a", "2026-12-04", -1.0), txn("b", "2026-12-03", -1.0, merchant = "shop"), txn("c", "2026-12-02", -1.0, merchant = "shop"), txn("d", "2026-12-01", -1.0, "DINING"))
        assertEquals("a", nextToLookAt(list, "b")?.id)
        assertEquals("b", nextToLookAt(list, "a")?.id)
        assertNull(nextToLookAt(list.takeLast(1), "d"))
        assertTrue(txn("e", "2026-12-01", -1.0, "DINING").copy(suggestedBillId = "x").needsLook)
        assertTrue(txn("e", "2026-12-01", -1.0, "DINING").copy(billId = "x", oldPrice = 2.0).needsLook)
        assertEquals(listOf(false, true), listOf(11.0, 12.0).map { txn("e", "2026-12-01", -it, null).copy(suggestedBillId = "x", suggestedBillAmount = 10.0).atAnotherPrice })
    }

    @Test fun `days come newest first, and a broken date is left out`() {
        val days = byDay(listOf(txn("a", "2026-12-02", -1.0), txn("b", "", -1.0), txn("c", "2026-12-03", -1.0), txn("d", "2026-12-02", -1.0)))
        assertEquals(listOf(LocalDate.of(2026, 12, 3) to listOf("c"), LocalDate.of(2026, 12, 2) to listOf("a", "d")), days.map { it.first to it.second.map(Txn::id) })
    }

    @Test fun `parts add up to the cent, and names that stand for many payees are known`() {
        assertEquals(0L, centsLeft(-0.3, listOf(0.1, 0.2)))
        assertEquals(5L, centsLeft(-0.3, listOf(0.25, null)))
        assertEquals(-10L, centsLeft(0.3, listOf(0.4)))
        assertTrue(coversManyPayees("zelle to pat"))
        assertFalse(coversManyPayees("checkers"))
    }

    @Test fun `the budget adds bank purchases to typed amounts, and leaves bills as planned`() {
        val config = BudgetConfig(categoryBudgets = listOf(CategoryBudget(key = "GROCERIES", kind = BudgetCategoryKind.VARIABLE, target = 400.0, manualSpent = 0.1)))
        val sum = computeBudgetSummary(config, mapOf(BillGeneralCategory.UTILITIES to 80.0), 1000.0, listOf("me" to "Me", "you" to "You"), mapOf("GROCERIES" to 0.2, "UTILITIES" to 75.0, "HOME" to 12.0, personalBudgetKey("me") to 9.0))
        val rows = (sum.variableRows + sum.personalRows + sum.billRows).associateBy { it.key }
        assertEquals(0.3, rows.getValue("GROCERIES").actual, 0.0)
        assertEquals(0.1, rows.getValue("GROCERIES").manual, 0.0)
        assertEquals(9.0, rows.getValue(personalBudgetKey("me")).actual, 0.0)
        assertEquals(80.0, rows.getValue("UTILITIES").actual, 0.0)
        assertEquals(75.0, rows.getValue("UTILITIES").bank, 0.0)
        assertEquals(0.0, rows.getValue("HOME").actual, 0.0)
    }
}
