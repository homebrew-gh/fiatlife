package com.fiatlife.app.domain.model

import org.junit.Assert.assertEquals
import org.junit.Test
import java.util.Calendar

/** Where paychecks go. The web app's `deposits.test.ts` has the same cases. */
class DepositsTest {
    private fun date(year: Int, month: Int, day: Int): Long = Calendar.getInstance().apply { clear(); set(year, month - 1, day) }.timeInMillis
    private val river = DirectDeposit("r", "River", goesTo = "BITCOIN", amount = 500.0)
    private val split = listOf(
        river,
        DirectDeposit("b", "Brokerage", goesTo = "INVESTMENT", amount = 10.0, isPercentage = true, sortOrder = 1),
        DirectDeposit("c", "Checking", goesTo = "CHECKING", isRemainder = true, sortOrder = 2)
    )
    private val places = placesFrom(listOf(BankAccount("chk", "Checking"), BankAccount("ira", "Old IRA", "RETIREMENT")), listOf(BitcoinWallet("w", "Stack", 1)))
    private fun List<PaycheckDeposit>.amounts() = map { it.accountName to it.amount }
    private fun log(id: String, day: Long, net: Double, deposits: List<PaycheckDeposit>? = null) = PaycheckLogEntry(id = id, payDate = day, grossPay = net, netPay = net, deposits = deposits)

    @Test
    fun goesToItsAccountElseWhatWasChosenElseWhatTheNameSuggests() {
        fun of(d: DirectDeposit) = placeOf(d, places).let { it.name to it.goesTo }
        assertEquals("Stack" to GoesTo.BITCOIN, of(DirectDeposit(accountName = "Cold", accountId = "w")))
        assertEquals("Checking" to GoesTo.CHECKING, of(DirectDeposit(accountName = " checking ")))
        assertEquals("River" to GoesTo.OTHER, of(DirectDeposit(accountName = "River", goesTo = "OTHER")))
        assertEquals("Cold" to GoesTo.BITCOIN, of(DirectDeposit(accountName = "Cold", accountId = "gone", goesTo = "BITCOIN")))
        assertEquals("River" to GoesTo.BITCOIN, of(DirectDeposit(accountName = "River")))
        assertEquals("Riverside Credit Union" to GoesTo.CHECKING, of(DirectDeposit(accountName = "Riverside Credit Union")))
        assertEquals("Fidelity" to GoesTo.INVESTMENT, of(DirectDeposit(accountName = "Fidelity", accountType = AccountType.INVESTMENT)))
        assertEquals("Ally" to GoesTo.SAVINGS, of(DirectDeposit(accountName = "Ally", accountType = AccountType.MONEY_MARKET)))
        assertEquals("Emergency savings" to GoesTo.SAVINGS, of(DirectDeposit(accountName = "Emergency savings")))
    }

    @Test
    fun splitsComeToTheNetPayToTheCent() {
        assertEquals(listOf("River" to 500.0, "Brokerage" to 165.05, "Checking" to 985.4), usualDeposits(split, 1650.45).amounts())
        assertEquals(listOf("River" to 300.0, "Checking" to 0.0), usualDeposits(split, 300.0).amounts())
        assertEquals(1150.45, unassigned(usualDeposits(listOf(river), 1650.45), 1650.45), 0.0)
        assertEquals(emptyList<PaycheckDeposit>(), usualDeposits(emptyList(), 1650.45))
        val typed = usualDeposits(split, 1000.0).map { if (it.id == "r") it.copy(amount = 700.0) else it }
        assertEquals(listOf("River" to 700.0, "Brokerage" to 100.0, "Checking" to 200.0), takeRest(typed, "c", 1000.0).amounts())
    }

    @Test
    fun addsUpByPlaceAndCountsAsSaved() {
        val may = date(2026, 5, 20)
        val pay = SalaryConfig(
            hourlyRate = 40.0, firstPaydayOfYearMillis = date(2026, 1, 9), directDeposits = split,
            paycheckLog = listOf(log("old", date(2026, 4, 17), 1000.0), log("a", date(2026, 5, 1), 1000.0, usualDeposits(split, 1000.0)), log("b", date(2026, 5, 15), 2000.0, usualDeposits(listOf(river), 2000.0)))
        )
        val t = depositTotals(pay.paycheckLog, places)
        assertEquals(listOf("River" to 1000.0, "Checking" to 400.0, "Brokerage" to 100.0), t.places.map { it.place.name to it.amount })
        assertEquals(listOf("old") to 1500.0, t.unrecorded.map { it.id } to t.unassigned)
        assertEquals(1500.0, depositTotals(pay.fillDeposits(setOf("old")).paycheckLog, places).places.first().amount, 0.0)

        val saved = savedFromPay(pay, places, may)
        assertEquals(1100.0, saved, 0.0)
        val s = computeBudgetSummary(defaultBudgetConfig(), emptyMap(), 5000.0, bank = mapOf("SAVINGS" to 50.0), savedFromPay = saved)
        assertEquals(listOf(1150.0, 1150.0, 3850.0), listOf(savingsAmount(s), s.totalActual, s.remaining))
    }
}
