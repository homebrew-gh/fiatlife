package com.fiatlife.app.domain.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test
import java.util.Calendar

/** Trying a different paycheck. The tax cases are the web's `payModel.test.ts`. */
class PayTrialTest {
    private val now = Calendar.getInstance().apply { clear(); set(2026, Calendar.DECEMBER, 21, 12, 0) }.timeInMillis
    private val pay = SalaryConfig(hourlyRate = 50.0, state = "PA", overtimeMultiplier = 1.5)
    private val regular401k = Deduction(id = "k", name = "401k", amount = 6.0, isPercentage = true)

    private fun assertMoney(expected: Double, actual: Double) = assertEquals(expected, actual, 0.02)
    private fun calc(c: SalaryConfig, usual: SalaryConfig = c) = PaycheckCalculator.calculate(c, now, usual)

    @Test
    fun federalRateFromAStubHoldsForTheUsualPayOnly() {
        val typed = pay.copy(taxOverrides = TaxOverrides(customFederalTaxRate = 0.1))
        assertMoney(400.0, calc(typed).federalTax)
        assertMoney(400.0 + 300 * 0.22, calc(typed.copy(overtimeHours = 4.0), typed).federalTax)
        val none = pay.copy(taxOverrides = TaxOverrides(customFederalTaxRate = 0.0))
        assertMoney(0.0, calc(none.copy(overtimeHours = 4.0), none).federalTax)
    }

    @Test
    fun pennsylvaniaTaxesA401k() {
        val c = pay.copy(preTaxDeductions = listOf(regular401k))
        assertMoney(4_000 * 0.0307, calc(c).stateTax)
        assertMoney(3_760 * 0.038, calc(c.copy(state = "IA")).stateTax)
        assertEquals(false, Deduction(name = "401k loan").isRetirement)
    }

    @Test
    fun savesOnlyWhatWasTried() {
        val saved = pay.savingTrial(pay.forTrying(now).copy(hourlyRate = 55.0, preTaxDeductions = listOf(regular401k)), "r", now)
        assertEquals(pay.copy(hourlyRate = 55.0, preTaxDeductions = listOf(regular401k)), saved)
        assertEquals(pay, pay.savingTrial(pay.forTrying(now), "r", now))
    }

    @Test
    fun savesARateAsARaiseWhereRaisesAreOnRecord() {
        val raised = pay.copy(payRateHistory = listOf(PayRateChange(id = "a", effectiveDate = now - 1_000, payType = PayType.HOURLY, hourlyRate = 52.0)))
        assertEquals(52.0, raised.forTrying(now).hourlyRate, 0.0)
        assertEquals(raised, raised.savingTrial(raised.forTrying(now), "r", now))
        val saved = raised.savingTrial(raised.forTrying(now).copy(hourlyRate = 60.0), "r", now)
        assertNotEquals(raised, saved)
        assertEquals(60.0, SalarySummary.effectiveRateAt(saved, now).hourlyRate, 0.0)
        assertEquals(50.0, saved.hourlyRate, 0.0)
    }
}
