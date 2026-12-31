package com.fiatlife.app.domain.model

/** A copy to try changes on: the pay rate in effect now, with no raises on record to win over the one tried. */
fun SalaryConfig.forTrying(now: Long = System.currentTimeMillis()): SalaryConfig {
    val rate = SalarySummary.effectiveRateAt(this, now)
    return copy(
        payType = rate.payType,
        hourlyRate = rate.hourlyRate,
        annualSalary = rate.annualSalary,
        standardHoursPerPeriod = rate.standardHoursPerPeriod,
        payRateHistory = emptyList()
    )
}

/**
 * The pay setup with what was tried saved to it. Where raises are on record they
 * decide the rate, so a different one is added as a raise from today.
 */
fun SalaryConfig.savingTrial(trial: SalaryConfig, raiseId: String, now: Long = System.currentTimeMillis()): SalaryConfig {
    val kept = copy(
        overtimeHours = trial.overtimeHours,
        overtimeMultiplier = trial.overtimeMultiplier,
        preTaxDeductions = trial.preTaxDeductions,
        postTaxDeductions = trial.postTaxDeductions,
        taxOverrides = trial.taxOverrides
    )
    val rate = SalarySummary.effectiveRateAt(trial, now)
    if (rate == SalarySummary.effectiveRateAt(this, now)) return kept
    if (payRateHistory.none { it.effectiveDate <= now }) {
        return kept.copy(
            payType = rate.payType,
            hourlyRate = rate.hourlyRate,
            annualSalary = rate.annualSalary,
            standardHoursPerPeriod = rate.standardHoursPerPeriod
        )
    }
    return kept.copy(
        payRateHistory = payRateHistory + PayRateChange(
            id = raiseId,
            effectiveDate = now,
            payType = rate.payType,
            hourlyRate = rate.hourlyRate,
            annualSalary = rate.annualSalary,
            standardHoursPerPeriod = rate.standardHoursPerPeriod
        )
    )
}
