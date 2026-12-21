package com.fiatlife.app.domain.model

import kotlinx.serialization.Serializable

@Serializable
data class BillPayment(
    val date: Long = 0L,
    val amount: Double = 0.0
)

@Serializable
data class StatementEntry(
    val hash: String = "",
    val addedAt: Long = 0L,
    val label: String = ""
)

@Serializable
data class BillStatusEvent(
    val date: Long = 0L,
    /** e.g. cancelled, activated, skipped_interval */
    val type: String = "",
    val note: String = ""
)

/** How the credit card minimum payment is determined. */
@Serializable
enum class CreditCardMinPaymentType {
    /** Fixed dollar amount (e.g. $25). */
    FIXED,
    /** Percentage of current balance (e.g. 2%). */
    PERCENT_OF_BALANCE,
    /** Pay full balance (minimum = balance). */
    FULL_BALANCE
}

@Serializable
data class CreditCardDetails(
    /** Current balance owed (updated when you record a payment or enter a new statement). */
    val currentBalance: Double = 0.0,
    /** Annual percentage rate (e.g. 0.1999 for 19.99% APR). */
    val apr: Double = 0.0,
    val minimumPaymentType: CreditCardMinPaymentType = CreditCardMinPaymentType.PERCENT_OF_BALANCE,
    /** For FIXED: dollar amount. For PERCENT_OF_BALANCE: percentage 0–100. Ignored for FULL_BALANCE. */
    val minimumPaymentValue: Double = 2.0,
    /** Optional: interest charged last period (for tracking). */
    val interestChargedLastPeriod: Double = 0.0
) {
    /** Compute minimum payment due based on current balance. */
    fun minimumDue(balance: Double): Double = when (minimumPaymentType) {
        CreditCardMinPaymentType.FIXED -> minimumPaymentValue.coerceAtLeast(0.0)
        CreditCardMinPaymentType.PERCENT_OF_BALANCE -> (balance * (minimumPaymentValue / 100.0)).coerceAtLeast(0.0)
        CreditCardMinPaymentType.FULL_BALANCE -> balance.coerceAtLeast(0.0)
    }

    /** Estimated interest next month: balance * APR/12. */
    fun estimatedMonthlyInterest(balance: Double): Double =
        if (apr <= 0 || balance <= 0) 0.0 else balance * (apr / 12.0)
}

/** Recurrence unit for advanced schedules (e.g., every 2 years). */
@Serializable
enum class BillRecurrenceUnit {
    DAY,
    WEEK,
    MONTH,
    YEAR
}

/** General bill category for high-level grouping (header totals, dashboard). */
@Serializable
enum class BillGeneralCategory {
    AUTO,
    UTILITIES,
    HOME,
    HEALTH,
    CREDIT_LOANS,
    SUBSCRIPTION,
    PERSONAL,
    OTHER;

    val displayName: String
        get() = when (this) {
            AUTO -> "Auto"
            UTILITIES -> "Utilities"
            HOME -> "Home"
            HEALTH -> "Health"
            CREDIT_LOANS -> "Credit/Loans"
            SUBSCRIPTION -> "Subscription"
            PERSONAL -> "Personal"
            OTHER -> "Other"
        }
}

/** Specific subcategory under a general category; each has a [generalCategory]. */
@Serializable
enum class BillSubcategory(val generalCategory: BillGeneralCategory) {
    // Home
    MORTGAGE_RENT(BillGeneralCategory.HOME),
    HOME_INSURANCE(BillGeneralCategory.HOME),
    INTERNET(BillGeneralCategory.HOME),
    PHONE(BillGeneralCategory.HOME),
    HOA(BillGeneralCategory.HOME),
    PROPERTY_TAX(BillGeneralCategory.HOME),
    // Utilities
    ELECTRIC(BillGeneralCategory.UTILITIES),
    GAS_HEATING(BillGeneralCategory.UTILITIES),
    WATER_SEWER(BillGeneralCategory.UTILITIES),
    TRASH(BillGeneralCategory.UTILITIES),
    // Auto
    CAR_PAYMENT(BillGeneralCategory.AUTO),
    CAR_INSURANCE(BillGeneralCategory.AUTO),
    GAS_FUEL(BillGeneralCategory.AUTO),
    // Credit/Loans
    CREDIT_CARD(BillGeneralCategory.CREDIT_LOANS),
    STUDENT_LOAN(BillGeneralCategory.CREDIT_LOANS),
    OTHER_LOAN(BillGeneralCategory.CREDIT_LOANS),
    // Subscription
    EDUCATION(BillGeneralCategory.SUBSCRIPTION),
    FINANCE(BillGeneralCategory.SUBSCRIPTION),
    FOOD(BillGeneralCategory.SUBSCRIPTION),
    GAMING(BillGeneralCategory.SUBSCRIPTION),
    HEALTH_WELLNESS(BillGeneralCategory.SUBSCRIPTION),
    SUB_HOME(BillGeneralCategory.SUBSCRIPTION),
    MUSIC(BillGeneralCategory.SUBSCRIPTION),
    NEWS_MEDIA(BillGeneralCategory.SUBSCRIPTION),
    PET_CARE(BillGeneralCategory.SUBSCRIPTION),
    TRAVEL(BillGeneralCategory.SUBSCRIPTION),
    SHOPPING(BillGeneralCategory.SUBSCRIPTION),
    SOFTWARE(BillGeneralCategory.SUBSCRIPTION),
    STREAMING(BillGeneralCategory.SUBSCRIPTION),
    FIREARM(BillGeneralCategory.SUBSCRIPTION),
    VEHICLE(BillGeneralCategory.SUBSCRIPTION),
    OTHER_SUBSCRIPTION(BillGeneralCategory.SUBSCRIPTION),
    // Health
    GYM_FITNESS(BillGeneralCategory.HEALTH),
    MEDICAL(BillGeneralCategory.HEALTH),
    // Personal
    GROCERIES(BillGeneralCategory.PERSONAL),
    CHILDCARE(BillGeneralCategory.PERSONAL),
    PET(BillGeneralCategory.PERSONAL),
    // Other
    OTHER(BillGeneralCategory.OTHER);

    val displayName: String
        get() = when (this) {
            MORTGAGE_RENT -> "Mortgage/Rent"
            HOME_INSURANCE -> "Home Insurance"
            INTERNET -> "Internet"
            PHONE -> "Phone"
            HOA -> "HOA"
            PROPERTY_TAX -> "Property Tax"
            ELECTRIC -> "Electric"
            GAS_HEATING -> "Gas/Heating"
            WATER_SEWER -> "Water/Sewer"
            TRASH -> "Trash"
            CAR_PAYMENT -> "Car Payment"
            CAR_INSURANCE -> "Car Insurance"
            GAS_FUEL -> "Gas/Fuel"
            CREDIT_CARD -> "Credit Card"
            STUDENT_LOAN -> "Student Loan"
            OTHER_LOAN -> "Other Loan"
            EDUCATION -> "Education"
            FINANCE -> "Finance"
            FOOD -> "Food"
            GAMING -> "Gaming"
            HEALTH_WELLNESS -> "Health/Wellness"
            SUB_HOME -> "Home"
            MUSIC -> "Music"
            NEWS_MEDIA -> "News/Media"
            PET_CARE -> "Pet Care"
            TRAVEL -> "Travel"
            SHOPPING -> "Shopping"
            SOFTWARE -> "Software"
            STREAMING -> "Streaming"
            FIREARM -> "Firearm"
            VEHICLE -> "Vehicle"
            OTHER_SUBSCRIPTION -> "Other"
            GYM_FITNESS -> "Gym/Fitness"
            MEDICAL -> "Medical"
            GROCERIES -> "Groceries"
            CHILDCARE -> "Childcare"
            PET -> "Pet"
            OTHER -> "Other"
        }

    val icon: String
        get() = when (this) {
            MORTGAGE_RENT -> "home"
            HOME_INSURANCE -> "shield"
            INTERNET -> "wifi"
            PHONE -> "phone_android"
            HOA -> "apartment"
            PROPERTY_TAX -> "account_balance"
            ELECTRIC -> "bolt"
            GAS_HEATING -> "local_fire_department"
            WATER_SEWER -> "water_drop"
            TRASH -> "delete"
            CAR_PAYMENT -> "directions_car"
            CAR_INSURANCE -> "shield"
            GAS_FUEL -> "local_gas_station"
            CREDIT_CARD -> "credit_card"
            STUDENT_LOAN -> "school"
            OTHER_LOAN -> "account_balance"
            EDUCATION -> "school"
            FINANCE -> "account_balance"
            FOOD -> "restaurant"
            GAMING -> "sports_esports"
            HEALTH_WELLNESS -> "fitness_center"
            SUB_HOME -> "home"
            MUSIC -> "music_note"
            NEWS_MEDIA -> "newspaper"
            PET_CARE -> "pets"
            TRAVEL -> "flight"
            SHOPPING -> "shopping_cart"
            SOFTWARE -> "computer"
            STREAMING -> "tv"
            FIREARM -> "shield"
            VEHICLE -> "directions_car"
            OTHER_SUBSCRIPTION -> "subscriptions"
            GYM_FITNESS -> "fitness_center"
            MEDICAL -> "medical_services"
            GROCERIES -> "shopping_cart"
            CHILDCARE -> "child_care"
            PET -> "pets"
            OTHER -> "receipt"
        }
}

fun BillSubcategory.label(treatMortgageRentAsMortgage: Boolean = false): String =
    if (this == BillSubcategory.MORTGAGE_RENT && treatMortgageRentAsMortgage) {
        "Mortgage"
    } else {
        displayName
    }

@Serializable
data class Bill(
    val id: String = "",
    val name: String = "",
    val amount: Double = 0.0,
    @Deprecated("Use subcategory instead") val category: BillCategory = BillCategory.OTHER,
    val subcategory: BillSubcategory? = null,
    val frequency: BillFrequency = BillFrequency.MONTHLY,
    val dueDay: Int = 1,
    val autoPay: Boolean = false,
    /** Optional explicit next renewal/due date (epoch millis, start of day). */
    val renewalDateMillis: Long? = null,
    /** Optional initial purchase/start date (epoch millis, start of day). */
    val initialPurchaseDateMillis: Long? = null,
    /** Optional explicit recurrence unit for advanced intervals (e.g. YEAR). */
    val recurrenceUnit: BillRecurrenceUnit? = null,
    /** Optional explicit recurrence interval count (e.g. 2 + YEAR = every 2 years). */
    val recurrenceIntervalCount: Int = 1,
    /** Optional timezone identifier for external systems; currently informational. */
    val recurrenceTimezone: String? = null,
    /** Explicit recurrence toggle. False means one-time/non-recurring bill. */
    val isRecurring: Boolean = true,
    /** Optional date until this price/schedule is valid (useful for fixed-rate terms). */
    val rateValidUntilMillis: Long? = null,
    /** Subscription currently cancelled/inactive. */
    val isCancelled: Boolean = false,
    val cancelledAt: Long? = null,
    val statusHistory: List<BillStatusEvent> = emptyList(),
    val accountName: String = "",
    val notes: String = "",
    val attachmentHashes: List<String> = emptyList(),
    val statementEntries: List<StatementEntry> = emptyList(),
    val paymentHistory: List<BillPayment> = emptyList(),
    val isPaid: Boolean = false,
    val lastPaidDate: Long? = null,
    val createdAt: Long = 0L,
    val updatedAt: Long = 0L,
    val creditCardDetails: CreditCardDetails? = null,
    /** When set, this bill represents the monthly payment for the linked credit/loan account (Debt tab). */
    val linkedCreditAccountId: String? = null,
    /** Optional normalized company/payee identity for recurring bill tracking. */
    val linkedBillerId: String? = null,
    /** Human-readable biller/company label used for matching and display. */
    val billerName: String = "",
    /** When set, this bill is paid from this bank account (Settings → Payment accounts). */
    val payFromBankAccountId: String? = null,
    /** When set, this bill is paid from this credit/loan account (Debt tab). */
    val payFromCreditAccountId: String? = null,
    /** Whose bill it is in a shared household (a user id); null counts as whoever entered it. */
    val personUserId: String? = null,
    /** Whether someone outside the household pays it: none, full, or partial with [coveredAmount]. */
    val coverage: String = "none",
    val coveredAmount: Double? = null,
    val coveredBy: String = ""
) {
    /** What the household itself pays of [full]: all of it, less the part someone else covers. */
    fun carriedAmount(full: Double): Double = when (coverage) {
        "full" -> 0.0
        "partial" -> (full - (coveredAmount ?: 0.0)).coerceAtLeast(0.0)
        else -> full
    }

    /** The bill as totals count it. Lists show the bill itself, in full. Mirrors web `carriedBill`. */
    fun carried(): Bill =
        if (coverage != "full" && coverage != "partial") this
        else copy(amount = carriedAmount(effectiveAmountDue()), creditCardDetails = null)


    /** Resolved subcategory: [subcategory] if set, else derived from legacy [category]. */
    val effectiveSubcategory: BillSubcategory
        get() = subcategory ?: fromLegacyCategory(category)

    /** General category for this bill (from [effectiveSubcategory]). */
    val effectiveGeneralCategory: BillGeneralCategory
        get() = effectiveSubcategory.generalCategory

    /** True if this bill is tracked as a credit card (has credit card–specific fields). */
    fun isCreditCard(): Boolean = creditCardDetails != null

    /** True if this bill is a credit card or linked to a credit/loan account (Debt tab). */
    fun isCreditOrLoan(): Boolean = isCreditCard() || linkedCreditAccountId != null

    fun canSkipInterval(): Boolean =
        isRecurring &&
            !isCancelled &&
            effectiveGeneralCategory == BillGeneralCategory.SUBSCRIPTION &&
            (effectiveSubcategory == BillSubcategory.FOOD || effectiveSubcategory == BillSubcategory.HEALTH_WELLNESS)

    /** Amount due this period: for credit cards, computed minimum due; otherwise bill.amount. */
    fun effectiveAmountDue(): Double = creditCardDetails?.let { cc ->
        cc.minimumDue(cc.currentBalance)
    } ?: amount

    /** Estimated interest next month (credit cards only). */
    fun estimatedMonthlyInterest(): Double = creditCardDetails?.estimatedMonthlyInterest(creditCardDetails.currentBalance) ?: 0.0

    /** Statements to show: statementEntries if present, else legacy attachmentHashes with placeholder dates. */
    fun statementsOrderedByDate(): List<StatementEntry> {
        if (statementEntries.isNotEmpty()) return statementEntries.sortedByDescending { it.addedAt }
        return attachmentHashes.map { StatementEntry(hash = it, addedAt = updatedAt, label = "Statement") }
            .sortedByDescending { it.addedAt }
    }

    /** Total amount paid in the current calendar year. */
    fun annualTotalPaidSoFar(): Double {
        val cal = java.util.Calendar.getInstance()
        cal.set(java.util.Calendar.MONTH, java.util.Calendar.JANUARY)
        cal.set(java.util.Calendar.DAY_OF_MONTH, 1)
        cal.set(java.util.Calendar.HOUR_OF_DAY, 0)
        cal.set(java.util.Calendar.MINUTE, 0)
        cal.set(java.util.Calendar.SECOND, 0)
        cal.set(java.util.Calendar.MILLISECOND, 0)
        val yearStart = cal.timeInMillis
        return paymentHistory.filter { it.date >= yearStart }.sumOf { it.amount }
    }

    /**
     * Amount due for this bill in the month containing [monthAnchorMillis].
     * Counts all due occurrences in that month (e.g. weekly may occur 4-5 times).
     */
    fun dueAmountInMonth(monthAnchorMillis: Long): Double =
        effectiveAmountDue() * dueOccurrencesInMonth(monthAnchorMillis)

    /**
     * Amount due for this bill in the calendar year containing [yearAnchorMillis].
     */
    fun dueAmountInYear(yearAnchorMillis: Long): Double {
        val cal = java.util.Calendar.getInstance().apply {
            timeInMillis = yearAnchorMillis
            set(java.util.Calendar.MONTH, java.util.Calendar.JANUARY)
            set(java.util.Calendar.DAY_OF_MONTH, 1)
            set(java.util.Calendar.HOUR_OF_DAY, 0)
            set(java.util.Calendar.MINUTE, 0)
            set(java.util.Calendar.SECOND, 0)
            set(java.util.Calendar.MILLISECOND, 0)
        }
        var total = 0.0
        repeat(12) {
            total += dueAmountInMonth(cal.timeInMillis)
            cal.add(java.util.Calendar.MONTH, 1)
        }
        return total
    }

    /**
     * Number of due occurrences in the month containing [monthAnchorMillis].
     */
    fun dueOccurrencesInMonth(monthAnchorMillis: Long): Int {
        if (isCancelled) return 0
        val monthStart = startOfMonthMillis(monthAnchorMillis)
        val monthEnd = endOfMonthMillis(monthAnchorMillis)

        if (!isRecurring) {
            val oneTimeDue = oneTimeDueDateMillis() ?: return 0
            return if (oneTimeDue in monthStart..monthEnd) 1 else 0
        }

        val (unit, interval) = recurrenceConfig()
        val seed = when {
            renewalDateMillis != null -> renewalDateMillis
            initialPurchaseDateMillis != null -> firstDueDateFromAnchor(initialPurchaseDateMillis)
            else -> lastDueDateMillis() ?: nextDueDateMillis()
        } ?: return 0

        var occurrence = seed
        while (occurrence > monthEnd) {
            occurrence = addRecurrence(occurrence, unit, -interval)
            occurrence = applyDueDayForMonthBased(occurrence, dueDay.coerceIn(1, 31), unit)
        }
        while (occurrence < monthStart) {
            occurrence = addRecurrence(occurrence, unit, interval)
            occurrence = applyDueDayForMonthBased(occurrence, dueDay.coerceIn(1, 31), unit)
        }

        // Nothing was due before the first date of a bill that counts from the day it was added. A new
        // monthly or yearly bill still counts in full: this feeds the monthly totals.
        val counted = countsFromAdded() && frequency != BillFrequency.MONTHLY && frequency != BillFrequency.ANNUALLY
        val first = if (renewalDateMillis == null && !isCreditOrLoan() && counted) firstDueSinceAdded(System.currentTimeMillis()) else Long.MIN_VALUE
        var count = 0
        var cursor = occurrence
        while (cursor in monthStart..monthEnd) {
            if (cursor >= first) count++
            cursor = addRecurrence(cursor, unit, interval)
            cursor = applyDueDayForMonthBased(cursor, dueDay.coerceIn(1, 31), unit)
        }
        return count
    }

    /** Next due date (start of day) in ms. Handles MONTHLY; other frequencies use similar logic. */
    fun nextDueDateMillis(now: Long = System.currentTimeMillis()): Long? {
        if (!isRecurring) return oneTimeDueDateMillis()
        if (isCreditOrLoan()) {
            // Revolving debt: date only advances when the prior due date has passed.
            return creditLoanUpcomingDue(now)
        }
        val explicitRenewal = renewalDateMillis
        if (explicitRenewal != null) {
            val (unit, interval) = recurrenceConfig()
            var next: Long = explicitRenewal
            if (isPaid) {
                val reference = lastPaidDate ?: now
                while (next <= reference) {
                    next = addRecurrence(next, unit, interval)
                    next = applyDueDayForMonthBased(next, dueDay.coerceIn(1, 31), unit)
                }
            }
            return next
        }
        // No explicit renewal: don't advance the displayed due date until user marks paid for current cycle.
        val next = nextDueFromFrequency(now) ?: return null
        val (unit, interval) = recurrenceConfig()
        val previous = addRecurrence(next, unit, -interval)
        val previousDue = applyDueDayForMonthBased(previous, dueDay.coerceIn(1, 31), unit)
        // A bill that counts from the day it was added was never due before its first date.
        val existed = !countsFromAdded() || previousDue >= firstDueSinceAdded(now)
        val currentCycleDue = if (previousDue <= now && existed) previousDue else next
        val sevenDaysMs = 7L * 24L * 60L * 60L * 1000L
        val paidAndPastReset = lastPaidDate != null && now >= lastPaidDate + sevenDaysMs
        // Payment in history for this cycle (on or after previousDue) → show next cycle even without 7-day reset.
        val paidForCycleInHistory = paymentHistory.any { it.date >= previousDue && it.amount > 0.0 }
        return when {
            isPaidForCurrentCycle(now) -> next
            paidAndPastReset -> next
            paidForCycleInHistory -> next
            else -> currentCycleDue
        }
    }

    private fun nextDueFromFrequency(now: Long): Long? {
        val anchor = initialPurchaseDateMillis
        if (anchor != null) {
            val (unit, interval) = recurrenceConfig()
            // Treat initial purchase/start as the cycle anchor, not an immediately due date.
            // First due occurs after one full recurrence interval.
            var next = applyDueDayForMonthBased(startOfDayMillis(anchor), dueDay.coerceIn(1, 31), unit)
            next = addRecurrence(next, unit, interval)
            next = applyDueDayForMonthBased(next, dueDay.coerceIn(1, 31), unit)
            while (next <= now) {
                next = addRecurrence(next, unit, interval)
                next = applyDueDayForMonthBased(next, dueDay.coerceIn(1, 31), unit)
            }
            return next
        }

        val cal = java.util.Calendar.getInstance().apply { timeInMillis = now }
        val day = dueDay.coerceIn(1, 31)
        when (frequency) {
            BillFrequency.MONTHLY -> {
                cal.set(java.util.Calendar.DAY_OF_MONTH, day.coerceIn(1, cal.getActualMaximum(java.util.Calendar.DAY_OF_MONTH)))
                cal.set(java.util.Calendar.HOUR_OF_DAY, 0)
                cal.set(java.util.Calendar.MINUTE, 0)
                cal.set(java.util.Calendar.SECOND, 0)
                cal.set(java.util.Calendar.MILLISECOND, 0)
                if (cal.timeInMillis <= now)
                    cal.add(java.util.Calendar.MONTH, 1)
                cal.set(java.util.Calendar.DAY_OF_MONTH, day.coerceIn(1, cal.getActualMaximum(java.util.Calendar.DAY_OF_MONTH)))
                return cal.timeInMillis
            }
            BillFrequency.ANNUALLY -> {
                cal.set(java.util.Calendar.MONTH, java.util.Calendar.JANUARY)
                cal.set(java.util.Calendar.DAY_OF_MONTH, day.coerceIn(1, 31))
                cal.set(java.util.Calendar.HOUR_OF_DAY, 0)
                cal.set(java.util.Calendar.MINUTE, 0)
                cal.set(java.util.Calendar.SECOND, 0)
                cal.set(java.util.Calendar.MILLISECOND, 0)
                if (cal.timeInMillis <= now)
                    cal.add(java.util.Calendar.YEAR, 1)
                return cal.timeInMillis
            }
            else -> {
                // Every week, two weeks, or 2, 3 or 6 months: the due day alone doesn't say which one.
                val (unit, interval) = copy(recurrenceUnit = null, recurrenceIntervalCount = 1).recurrenceConfig()
                var next = firstDueSinceAdded(now)
                while (next <= now) next = applyDueDayForMonthBased(addRecurrence(next, unit, interval), day, unit)
                return next
            }
        }
    }

    /** Whether this bill's dates count from the day it was added (SCHEMA §6.1, Sam's ruling). */
    private fun countsFromAdded(): Boolean =
        initialPurchaseDateMillis == null

    /** The first due day on or after the day the bill was added. */
    private fun firstDueSinceAdded(now: Long): Long {
        val added = startOfDayMillis(if (createdAt > 0) createdAt else now)
        val due = dueDateForMonth(added)
        return if (due >= added) due else shiftCreditLoanCycle(due, 1)
    }

    /** Most recent due date (start of day) that is <= now; null if none. Used to detect past due. */
    fun lastDueDateMillis(now: Long = System.currentTimeMillis()): Long? {
        if (isCreditOrLoan()) {
            val currentDue = dueDateForMonth(now)
            if (now > endOfDayMillis(currentDue) && !hasQualifyingPaymentForCycle(currentDue)) {
                return currentDue
            }
            val previous = shiftCreditLoanCycle(currentDue, -1)
            return if (previous <= now) previous else null
        }
        if (!isRecurring) {
            val due = oneTimeDueDateMillis() ?: return null
            return if (due <= now) due else null
        }
        if (renewalDateMillis != null) {
            if (!isPaid) {
                val due = renewalDateMillis
                return if (due <= now) due else null
            }
            val next = nextDueDateMillis(now) ?: return null
            val (unit, interval) = recurrenceConfig()
            val previous = addRecurrence(next, unit, -interval)
            return if (previous <= now) previous else null
        }

        val next = nextDueDateMillis(now) ?: return null
        // An unpaid due date that has come is itself the latest one.
        if (next <= now) return next
        val cal = java.util.Calendar.getInstance()
        cal.timeInMillis = next
        when (frequency) {
            BillFrequency.MONTHLY -> cal.add(java.util.Calendar.MONTH, -1)
            BillFrequency.WEEKLY -> cal.add(java.util.Calendar.WEEK_OF_YEAR, -1)
            BillFrequency.BIWEEKLY -> cal.add(java.util.Calendar.WEEK_OF_YEAR, -2)
            BillFrequency.BIMONTHLY -> cal.add(java.util.Calendar.MONTH, -2)
            BillFrequency.QUARTERLY -> cal.add(java.util.Calendar.MONTH, -3)
            BillFrequency.SEMIANNUALLY -> cal.add(java.util.Calendar.MONTH, -6)
            BillFrequency.ANNUALLY -> cal.add(java.util.Calendar.YEAR, -1)
        }
        // Back to the 31st after a month that stopped at the 30th.
        val unit = if (frequency == BillFrequency.WEEKLY || frequency == BillFrequency.BIWEEKLY) BillRecurrenceUnit.WEEK else BillRecurrenceUnit.MONTH
        val lastDue = applyDueDayForMonthBased(cal.timeInMillis, dueDay.coerceIn(1, 31), unit)
        return if (lastDue <= now) lastDue else null
    }

    /** True if this bill is not paid and the due date (end of due day) has passed. */
    fun isPastDue(now: Long = System.currentTimeMillis()): Boolean {
        if (isCancelled) return false
        if (isCreditOrLoan()) {
            // No payment ever recorded in the app => don't assume missed payments (e.g. card added after due date).
            if (paymentHistory.isEmpty() && lastPaidDate == null) return false
            val currentDue = dueDateForMonth(now)
            if (now <= endOfDayMillis(currentDue)) return false
            if (hasQualifyingPaymentForCycle(currentDue)) return false
            // Late payment after due date should clear overdue until next due cycle.
            val paidAfterDue = paymentHistory.any { payment ->
                payment.amount > 0.0 &&
                    payment.date > endOfDayMillis(currentDue) &&
                    payment.date <= now
            } || (lastPaidDate?.let { it > endOfDayMillis(currentDue) && it <= now } == true)
            return !paidAfterDue
        }
        if (isPaidForCurrentCycle(now)) return false
        if (!isRecurring) {
            val due = oneTimeDueDateMillis() ?: return false
            val endOfDueDay = due + 86_400_000L - 1
            return now > endOfDueDay
        }
        // For anchored recurrence, bill cannot be overdue before the first cycle due date.
        initialPurchaseDateMillis?.let { anchor ->
            val firstDue = firstDueDateFromAnchor(anchor)
            val firstDueEnd = firstDue + 86_400_000L - 1
            if (now <= firstDueEnd) return false
        }
        val lastDue = lastDueDateMillis(now) ?: return false
        // Never mark a bill overdue before its first cycle after creation/start date.
        val startAnchor = initialPurchaseDateMillis ?: createdAt.takeIf { it > 0 }
        if (startAnchor != null && lastDue < startOfDayMillis(startAnchor)) return false
        // User paid for this cycle: payment on or after the due day, or any payment in history for that cycle.
        val paidForThisCycle = (lastPaidDate != null && lastPaidDate >= lastDue) ||
            paymentHistory.any { it.date >= lastDue && it.amount > 0.0 }
        if (paidForThisCycle) return false
        val endOfDueDay = lastDue + 86400_000L - 1
        return now > endOfDueDay
    }

    /**
     * UI-level paid state for recurring bills.
     * A recurring bill marked paid is re-armed 7 days after payment so
     * countdown + "Paid" action become active again for the next cycle.
     */
    fun isPaidForCurrentCycle(now: Long = System.currentTimeMillis()): Boolean {
        if (isCancelled) return true
        if (isCreditOrLoan()) {
            val cycleDue = creditLoanDueForStatus(now) ?: return false
            return hasQualifyingPaymentForCycle(cycleDue)
        }
        if (!isRecurring) return isPaid
        if (!isPaid) return false
        val paidAt = lastPaidDate ?: return true
        val resetAt = paidAt + (7L * 24L * 60L * 60L * 1000L)
        return now < resetAt
    }

    private fun oneTimeDueDateMillis(): Long? {
        renewalDateMillis?.let { return it }
        initialPurchaseDateMillis?.let { return startOfDayMillis(it) }
        return null
    }

    /** Returns the due date after skipping the current interval, or null if unavailable. */
    fun skippedNextDueDateMillis(): Long? {
        if (!isRecurring) return null
        val nextDue = nextDueDateMillis() ?: return null
        val (unit, interval) = recurrenceConfig()
        var skipped = addRecurrence(nextDue, unit, interval)
        skipped = applyDueDayForMonthBased(skipped, dueDay.coerceIn(1, 31), unit)
        return skipped
    }

    private fun recurrenceConfig(): Pair<BillRecurrenceUnit, Int> {
        val explicitInterval = recurrenceIntervalCount.coerceAtLeast(1)
        if (recurrenceUnit != null) return recurrenceUnit to explicitInterval
        return when (frequency) {
            BillFrequency.WEEKLY -> BillRecurrenceUnit.WEEK to 1
            BillFrequency.BIWEEKLY -> BillRecurrenceUnit.WEEK to 2
            BillFrequency.MONTHLY -> BillRecurrenceUnit.MONTH to 1
            BillFrequency.BIMONTHLY -> BillRecurrenceUnit.MONTH to 2
            BillFrequency.QUARTERLY -> BillRecurrenceUnit.MONTH to 3
            BillFrequency.SEMIANNUALLY -> BillRecurrenceUnit.MONTH to 6
            BillFrequency.ANNUALLY -> BillRecurrenceUnit.YEAR to 1
        }
    }

    private fun firstDueDateFromAnchor(anchorMillis: Long): Long {
        val (unit, interval) = recurrenceConfig()
        var firstDue = applyDueDayForMonthBased(startOfDayMillis(anchorMillis), dueDay.coerceIn(1, 31), unit)
        firstDue = addRecurrence(firstDue, unit, interval)
        return applyDueDayForMonthBased(firstDue, dueDay.coerceIn(1, 31), unit)
    }

    private fun addRecurrence(baseMillis: Long, unit: BillRecurrenceUnit, interval: Int): Long {
        val cal = java.util.Calendar.getInstance()
        cal.timeInMillis = baseMillis
        when (unit) {
            BillRecurrenceUnit.DAY -> cal.add(java.util.Calendar.DAY_OF_YEAR, interval)
            BillRecurrenceUnit.WEEK -> cal.add(java.util.Calendar.WEEK_OF_YEAR, interval)
            BillRecurrenceUnit.MONTH -> cal.add(java.util.Calendar.MONTH, interval)
            BillRecurrenceUnit.YEAR -> cal.add(java.util.Calendar.YEAR, interval)
        }
        return cal.timeInMillis
    }

    private fun applyDueDayForMonthBased(baseMillis: Long, day: Int, unit: BillRecurrenceUnit): Long {
        if (unit != BillRecurrenceUnit.MONTH && unit != BillRecurrenceUnit.YEAR) return baseMillis
        val cal = java.util.Calendar.getInstance()
        cal.timeInMillis = baseMillis
        cal.set(java.util.Calendar.DAY_OF_MONTH, day.coerceIn(1, cal.getActualMaximum(java.util.Calendar.DAY_OF_MONTH)))
        cal.set(java.util.Calendar.HOUR_OF_DAY, 0)
        cal.set(java.util.Calendar.MINUTE, 0)
        cal.set(java.util.Calendar.SECOND, 0)
        cal.set(java.util.Calendar.MILLISECOND, 0)
        return cal.timeInMillis
    }

    private fun startOfDayMillis(millis: Long): Long {
        val cal = java.util.Calendar.getInstance()
        cal.timeInMillis = millis
        cal.set(java.util.Calendar.HOUR_OF_DAY, 0)
        cal.set(java.util.Calendar.MINUTE, 0)
        cal.set(java.util.Calendar.SECOND, 0)
        cal.set(java.util.Calendar.MILLISECOND, 0)
        return cal.timeInMillis
    }

    private fun startOfMonthMillis(millis: Long): Long {
        val cal = java.util.Calendar.getInstance()
        cal.timeInMillis = millis
        cal.set(java.util.Calendar.DAY_OF_MONTH, 1)
        cal.set(java.util.Calendar.HOUR_OF_DAY, 0)
        cal.set(java.util.Calendar.MINUTE, 0)
        cal.set(java.util.Calendar.SECOND, 0)
        cal.set(java.util.Calendar.MILLISECOND, 0)
        return cal.timeInMillis
    }

    private fun endOfMonthMillis(millis: Long): Long {
        val cal = java.util.Calendar.getInstance()
        cal.timeInMillis = millis
        cal.set(java.util.Calendar.DAY_OF_MONTH, 1)
        cal.add(java.util.Calendar.MONTH, 1)
        cal.set(java.util.Calendar.HOUR_OF_DAY, 0)
        cal.set(java.util.Calendar.MINUTE, 0)
        cal.set(java.util.Calendar.SECOND, 0)
        cal.set(java.util.Calendar.MILLISECOND, 0)
        return cal.timeInMillis - 1
    }

    private fun creditLoanUpcomingDue(now: Long): Long? {
        val currentMonthDue = dueDateForMonth(now)
        return if (currentMonthDue > now) currentMonthDue else shiftCreditLoanCycle(currentMonthDue, 1)
    }

    /**
     * Payment status cycle:
     * - before/equal due day: evaluate current month due cycle
     * - after due day: evaluate next month due cycle
     */
    private fun creditLoanDueForStatus(now: Long): Long? {
        val currentMonthDue = dueDateForMonth(now)
        return if (now <= endOfDayMillis(currentMonthDue)) currentMonthDue else shiftCreditLoanCycle(currentMonthDue, 1)
    }

    private fun hasQualifyingPaymentForCycle(cycleDue: Long): Boolean {
        val previousCycleDue = shiftCreditLoanCycle(cycleDue, -1)
        val hasPaymentHistoryMatch = hasQualifyingPaymentBetween(
            startExclusive = previousCycleDue,
            endInclusive = cycleDue,
            minimumAmount = qualifyingPaymentMinimum()
        )
        if (hasPaymentHistoryMatch) return true

        // Backward compatibility: older rows may have only isPaid/lastPaidDate set.
        val legacyPaidAt = lastPaidDate ?: return false
        if (!isPaid) return false
        return legacyPaidAt > previousCycleDue && legacyPaidAt <= endOfDayMillis(cycleDue)
    }

    private fun hasQualifyingPaymentBetween(
        startExclusive: Long,
        endInclusive: Long,
        minimumAmount: Double
    ): Boolean {
        if (minimumAmount <= 0.0) return false
        return paymentHistory.any { payment ->
            payment.date > startExclusive &&
                payment.date <= endOfDayMillis(endInclusive) &&
                payment.amount + 0.0001 >= minimumAmount
        }
    }

    private fun qualifyingPaymentMinimum(): Double {
        if (isCreditOrLoan()) {
            // For revolving debt status, any payment in-cycle counts as activity.
            return 0.01
        }
        val explicit = amount.coerceAtLeast(0.0)
        if (explicit > 0.0) return explicit
        return effectiveAmountDue().coerceAtLeast(0.0)
    }

    private fun dueDateForMonth(anchorMillis: Long): Long {
        val cal = java.util.Calendar.getInstance().apply {
            timeInMillis = anchorMillis
            set(java.util.Calendar.DAY_OF_MONTH, dueDay.coerceIn(1, getActualMaximum(java.util.Calendar.DAY_OF_MONTH)))
            set(java.util.Calendar.HOUR_OF_DAY, 0)
            set(java.util.Calendar.MINUTE, 0)
            set(java.util.Calendar.SECOND, 0)
            set(java.util.Calendar.MILLISECOND, 0)
        }
        return cal.timeInMillis
    }

    private fun shiftCreditLoanCycle(baseDue: Long, months: Int): Long {
        val cal = java.util.Calendar.getInstance().apply {
            timeInMillis = baseDue
            add(java.util.Calendar.MONTH, months)
            set(java.util.Calendar.DAY_OF_MONTH, dueDay.coerceIn(1, getActualMaximum(java.util.Calendar.DAY_OF_MONTH)))
            set(java.util.Calendar.HOUR_OF_DAY, 0)
            set(java.util.Calendar.MINUTE, 0)
            set(java.util.Calendar.SECOND, 0)
            set(java.util.Calendar.MILLISECOND, 0)
        }
        return cal.timeInMillis
    }

    private fun endOfDayMillis(dayStartMillis: Long): Long = dayStartMillis + 86_400_000L - 1
}

private fun fromLegacyCategory(category: BillCategory): BillSubcategory = when (category) {
    BillCategory.MORTGAGE_RENT -> BillSubcategory.MORTGAGE_RENT
    BillCategory.ELECTRIC -> BillSubcategory.ELECTRIC
    BillCategory.GAS_HEATING -> BillSubcategory.GAS_HEATING
    BillCategory.WATER_SEWER -> BillSubcategory.WATER_SEWER
    BillCategory.TRASH -> BillSubcategory.TRASH
    BillCategory.INTERNET -> BillSubcategory.INTERNET
    BillCategory.PHONE -> BillSubcategory.PHONE
    BillCategory.CABLE_STREAMING -> BillSubcategory.STREAMING
    BillCategory.CAR_PAYMENT -> BillSubcategory.CAR_PAYMENT
    BillCategory.CAR_INSURANCE -> BillSubcategory.CAR_INSURANCE
    BillCategory.HOME_INSURANCE -> BillSubcategory.HOME_INSURANCE
    BillCategory.PROPERTY_TAX -> BillSubcategory.PROPERTY_TAX
    BillCategory.HOA -> BillSubcategory.HOA
    BillCategory.GROCERIES -> BillSubcategory.GROCERIES
    BillCategory.GAS_FUEL -> BillSubcategory.GAS_FUEL
    BillCategory.CHILDCARE -> BillSubcategory.CHILDCARE
    BillCategory.STUDENT_LOAN -> BillSubcategory.STUDENT_LOAN
    BillCategory.CREDIT_CARD -> BillSubcategory.CREDIT_CARD
    BillCategory.SUBSCRIPTION -> BillSubcategory.OTHER_SUBSCRIPTION
    BillCategory.GYM_FITNESS -> BillSubcategory.GYM_FITNESS
    BillCategory.PET -> BillSubcategory.PET
    BillCategory.OTHER -> BillSubcategory.OTHER
}

@Serializable
enum class BillCategory {
    MORTGAGE_RENT,
    ELECTRIC,
    GAS_HEATING,
    WATER_SEWER,
    TRASH,
    INTERNET,
    PHONE,
    CABLE_STREAMING,
    CAR_PAYMENT,
    CAR_INSURANCE,
    HOME_INSURANCE,
    PROPERTY_TAX,
    HOA,
    GROCERIES,
    GAS_FUEL,
    CHILDCARE,
    STUDENT_LOAN,
    CREDIT_CARD,
    SUBSCRIPTION,
    GYM_FITNESS,
    PET,
    OTHER;

    val displayName: String
        get() = when (this) {
            MORTGAGE_RENT -> "Mortgage/Rent"
            ELECTRIC -> "Electric"
            GAS_HEATING -> "Gas/Heating"
            WATER_SEWER -> "Water/Sewer"
            TRASH -> "Trash"
            INTERNET -> "Internet"
            PHONE -> "Phone"
            CABLE_STREAMING -> "Cable/Streaming"
            CAR_PAYMENT -> "Car Payment"
            CAR_INSURANCE -> "Car Insurance"
            HOME_INSURANCE -> "Home Insurance"
            PROPERTY_TAX -> "Property Tax"
            HOA -> "HOA"
            GROCERIES -> "Groceries"
            GAS_FUEL -> "Gas/Fuel"
            CHILDCARE -> "Childcare"
            STUDENT_LOAN -> "Student Loan"
            CREDIT_CARD -> "Credit Card"
            SUBSCRIPTION -> "Subscription"
            GYM_FITNESS -> "Gym/Fitness"
            PET -> "Pet"
            OTHER -> "Other"
        }

    val icon: String
        get() = when (this) {
            MORTGAGE_RENT -> "home"
            ELECTRIC -> "bolt"
            GAS_HEATING -> "local_fire_department"
            WATER_SEWER -> "water_drop"
            TRASH -> "delete"
            INTERNET -> "wifi"
            PHONE -> "phone_android"
            CABLE_STREAMING -> "tv"
            CAR_PAYMENT -> "directions_car"
            CAR_INSURANCE -> "shield"
            HOME_INSURANCE -> "security"
            PROPERTY_TAX -> "account_balance"
            HOA -> "apartment"
            GROCERIES -> "shopping_cart"
            GAS_FUEL -> "local_gas_station"
            CHILDCARE -> "child_care"
            STUDENT_LOAN -> "school"
            CREDIT_CARD -> "credit_card"
            SUBSCRIPTION -> "subscriptions"
            GYM_FITNESS -> "fitness_center"
            PET -> "pets"
            OTHER -> "receipt"
        }
}

@Serializable
enum class BillFrequency(val timesPerYear: Int) {
    WEEKLY(52),
    BIWEEKLY(26),
    MONTHLY(12),
    BIMONTHLY(6),
    QUARTERLY(4),
    SEMIANNUALLY(2),
    ANNUALLY(1);

    val displayName: String
        get() = name.lowercase().replaceFirstChar { it.uppercase() }
}
