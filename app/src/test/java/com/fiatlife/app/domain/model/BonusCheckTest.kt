package com.fiatlife.app.domain.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Calendar

/** A bonus paid on its own check. The web app's `bonusChecks.test.ts` has the same cases. */
class BonusCheckTest {
    private fun date(year: Int, month: Int, day: Int): Long = Calendar.getInstance().apply { clear(); set(year, month - 1, day) }.timeInMillis
    private fun assertMoney(expected: Double, actual: Double) = assertEquals(expected, actual, 0.005)

    private val jan9 = date(2026, 1, 9)
    private val asOf = date(2026, 5, 20)

    /** $3,000, 10% federal tax. */
    private fun check(day: Long, gross: Double = 3_000.0) = PaycheckLogEntry(
        id = "c$day", payDate = day, grossPay = gross, netPay = gross * 0.9, totalTaxes = gross * 0.1, overtimeHours = 4.0,
        earnings = listOf(PaycheckLineItem("r", "Regular", gross, 80.0)), taxes = listOf(PaycheckLineItem("f", "Federal income tax", gross * 0.1))
    )

    /** $10,000, 22% federal tax. */
    private fun bonus(day: Long, label: String = "Bonus", marked: Boolean? = null) = PaycheckLogEntry(
        id = "b$day", payDate = day, grossPay = 10_000.0, netPay = 7_800.0, totalTaxes = 2_200.0, bonus = marked,
        earnings = listOf(PaycheckLineItem("b", label, 10_000.0)), taxes = listOf(PaycheckLineItem("f", "Federal income tax", 2_200.0))
    )

    private fun pay(log: List<PaycheckLogEntry>): SalaryConfig = SalarySummary.applyInferredPayRatesForAllLogYears(
        SalaryConfig(hourlyRate = 37.5, standardHoursPerPeriod = 80.0, firstPaydayOfYearMillis = jan9, paycheckLog = log)
    )

    private fun year(c: SalaryConfig, asOf: Long): YtdSummary =
        SalarySummary.summarize(c, PaycheckCalculator.calculate(c, asOf), PaycheckCalculator.calculateAnnual(c, 0.0, 2026), 2026, asOf)

    private val ten = (0 until 10).map { check(date(2026, 1, 9 + it * 14)) }

    @Test
    fun isMarkedOrPaysOnlyABonus() {
        assertTrue(bonus(asOf).isBonusCheck)
        assertTrue(bonus(asOf, "Annual bonus").isBonusCheck)
        assertFalse(bonus(asOf, "Award").isBonusCheck)
        assertTrue(bonus(asOf, "Award", true).isBonusCheck)
        assertFalse(check(asOf).isBonusCheck)
        assertFalse(check(asOf).let { it.copy(earnings = it.earnings + PaycheckLineItem("b", "Bonus", 500.0)) }.isBonusCheck)
        assertFalse(PaycheckLogEntry().isBonusCheck)
    }

    @Test
    fun isNotARaiseInItsOwnYearOrTheNext() {
        val c = pay(ten + bonus(date(2026, 5, 18), "Award", true))
        assertEquals(0, SalarySummary.inferPayRatesFromLogs(c, 2026).raises.size)
        assertMoney(3_000.0, PaycheckCalculator.calculate(c, asOf).grossPay)
        val next = SalarySummary.inferPayRatesFromLogs(pay(c.paycheckLog + check(date(2027, 1, 8), 3_200.0)), 2027).raises.single()
        assertMoney(3_000.0, next.previousRegularGross)
        assertMoney(3_200.0, next.newRegularGross)
    }

    @Test
    fun isNotTheStartingPay() {
        val start = SalarySummary.inferPayRatesFromLogs(pay(listOf(bonus(date(2026, 1, 5))) + ten), 2026).startingRate!!
        assertEquals(jan9, start.effectiveDate)
        assertMoney(3_000.0, start.regularGrossPerPaycheck)
    }

    @Test
    fun addsWhatItPaidToTheYearAndNothingElse() {
        val without = year(pay(ten), asOf)
        val with = year(pay(ten + bonus(date(2026, 5, 18))), asOf)
        assertMoney(without.grossPay + 10_000, with.grossPay)
        assertMoney(without.totalTaxes + 2_200, with.totalTaxes)
        val (a, b) = without.annualExtrapolation to with.annualExtrapolation
        assertMoney(a.annualGrossPay + 10_000, b.annualGrossPay)
        assertMoney(a.annualNetPay + 7_800, b.annualNetPay)
        assertMoney(a.annualTotalTaxes + 2_200, b.annualTotalTaxes)
        assertMoney(4.0, b.averageOvertimeHoursPerPaycheck)
        assertEquals(10, b.basedOnPaychecks)
        assertEquals(a.remainingPaychecksProjected, b.remainingPaychecksProjected)
        assertMoney(a.perPaycheckNet, b.perPaycheckNet)
        assertMoney(without.netVariance, with.netVariance)
        assertEquals(10, with.paycheckCount)
        assertEquals(without.remainingPaychecks, with.remainingPaychecks)
    }

    @Test
    fun leavesItsPaydayToThePaycheck() {
        val last = ten.last().payDate
        assertEquals(listOf(last), SalarySummary.missingPaydaysForYear(pay(ten.dropLast(1) + bonus(last)), 2026, asOf))
        val only = pay(listOf(bonus(date(2026, 5, 18))))
        assertEquals(jan9, SalarySummary.resolvePaydayAnchor(only, 2026, asOf))
        assertEquals(10, SalarySummary.missingPaydaysForYear(only, 2026, asOf).size)
    }

    @Test
    fun comesOnTopOfTheMonthsPaychecks() {
        val without = SalarySummary.computeMonthlyTakeHome(pay(ten), asOf, asOf)
        val with = SalarySummary.computeMonthlyTakeHome(pay(ten + bonus(date(2026, 5, 29), "Award", true)), asOf, asOf)
        assertMoney(without.totalTakeHome + 7_800, with.totalTakeHome)
        assertMoney(without.remainingPaycheckCount, with.remainingPaycheckCount)
        assertMoney(10_000.0, with.loggedBonusTotal)
    }

    @Test
    fun loggedFirstItKeepsTheYearsEstimate() {
        val early = date(2026, 1, 6)
        val none = year(pay(emptyList()), early).annualExtrapolation
        val one = year(pay(listOf(bonus(date(2026, 1, 5)))), early).annualExtrapolation
        assertMoney(none.annualGrossPay + 10_000, one.annualGrossPay)
        assertMoney(3_000.0, one.perPaycheckGross)
    }
}
