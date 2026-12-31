package com.fiatlife.app.data.server

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import java.math.BigDecimal
import java.math.RoundingMode
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId

/**
 * The app keeps the record shapes it has always had ([com.fiatlife.app.domain.model.Bill], …). This
 * turns them into the server's columns and back (SCHEMA §2, §8.4). The web app has the same table in
 * `apps/web/web/src/lib/server/map.ts`; a change to one needs the same change in the other.
 *
 * Money crosses as strings of dollars and cents, calendar dates as YYYY-MM-DD (the app holds local
 * midnight in milliseconds), instants as ISO 8601 UTC.
 */
enum class ColKind { TEXT, MONEY, DATE, INSTANT, PLAIN, LIST, /** A list whose items name an account. */ PLACES, REF }

/** [key] is the app's name, [column] the server's; [optional] columns may be emptied. */
data class Col(val key: String, val column: String, val kind: ColKind, val optional: Boolean = false)

private fun snake(s: String) = s.replace(Regex("[A-Z]")) { "_" + it.value.lowercase() }
private fun need(kind: ColKind, vararg names: String) = names.map { Col(it, snake(it), kind) }
private fun opt(kind: ColKind, vararg names: String) = names.map { Col(it, snake(it), kind, true) }

object RecordTypes {
    const val COMPANY = "company"
    const val BILL = "bill"
    const val BILL_PAYMENT = "bill_payment"
    const val CREDIT_ACCOUNT = "credit_account"
    const val BANK_ACCOUNT = "bank_account"
    const val BTC_WALLET = "btc_wallet"
    const val CASH_HOLDING = "cash_holding"
    const val GOAL = "goal"
    const val MONTHLY_BUDGET = "monthly_budget"
    const val PAYCHECK_SETTINGS = "paycheck_settings"
    const val PAY_CHANGE = "pay_change"
    const val PAYCHECK = "paycheck"

    val PLURALS = mapOf(
        COMPANY to "companies", BILL to "bills", BILL_PAYMENT to "bill-payments", CREDIT_ACCOUNT to "credit-accounts",
        BANK_ACCOUNT to "bank-accounts", BTC_WALLET to "btc-wallets", CASH_HOLDING to "cash-holdings", GOAL to "goals",
        MONTHLY_BUDGET to "monthly-budgets", PAYCHECK_SETTINGS to "paycheck-settings", PAY_CHANGE to "pay-changes", PAYCHECK to "paychecks"
    )

    val COLUMNS: Map<String, List<Col>> = mapOf(
        COMPANY to need(ColKind.TEXT, "name") + Col("linkedBillId", "linked_bill_id", ColKind.REF, true) + need(ColKind.PLAIN, "isArchived"),
        BILL to need(ColKind.TEXT, "name") + need(ColKind.MONEY, "amount") +
            need(ColKind.PLAIN, "subcategory", "frequency", "dueDay", "autoPay", "recurrenceIntervalCount", "isRecurring", "isCancelled", "isPaid") +
            Col("category", "legacy_category", ColKind.TEXT, true) +
            Col("renewalDateMillis", "renewal_date", ColKind.DATE, true) +
            Col("initialPurchaseDateMillis", "initial_purchase_date", ColKind.DATE, true) +
            Col("rateValidUntilMillis", "rate_valid_until", ColKind.DATE, true) +
            Col("lastPaidDate", "last_paid_date", ColKind.DATE, true) +
            Col("cancelledAt", "cancelled_utc", ColKind.INSTANT, true) +
            opt(ColKind.PLAIN, "recurrenceUnit", "creditCardDetails") +
            opt(ColKind.TEXT, "recurrenceTimezone", "accountName", "notes", "billerName") +
            need(ColKind.LIST, "statusHistory") +
            opt(ColKind.TEXT, "personUserId", "coveredBy") + need(ColKind.PLAIN, "coverage") + opt(ColKind.MONEY, "coveredAmount") +
            Col("linkedBillerId", "company_id", ColKind.REF, true) +
            Col("linkedCreditAccountId", "credit_account_id", ColKind.REF, true) +
            Col("payFromBankAccountId", "pay_from_bank_account_id", ColKind.REF, true) +
            Col("payFromCreditAccountId", "pay_from_credit_account_id", ColKind.REF, true),
        BILL_PAYMENT to listOf(Col("date", "paid_date", ColKind.DATE)) + need(ColKind.MONEY, "amount"),
        CREDIT_ACCOUNT to need(ColKind.TEXT, "name") + Col("type", "account_type", ColKind.PLAIN) +
            opt(ColKind.TEXT, "institution", "accountNumberLast4", "notes", "simplefinAccountKey") +
            need(ColKind.PLAIN, "apr", "deferredInterest", "dueDay", "minimumPaymentType", "minimumPaymentValue", "annualFeeFrequency") +
            need(ColKind.PLAIN, "propertyTaxEscrowed", "homeInsuranceEscrowed", "hoaEscrowed", "pmiEscrowed") +
            opt(ColKind.PLAIN, "standardApr", "promotionalApr", "promotionAppliesTo", "termMonths") +
            opt(ColKind.DATE, "promotionalAprEndDate", "startDate", "endDate") +
            Col("annualFeeRenewalDateMillis", "annual_fee_renewal_date", ColKind.DATE, true) +
            Col("statementBalanceAsOfMillis", "statement_balance_as_of_utc", ColKind.INSTANT, true) +
            Col("simplefinBalanceAsOf", "simplefin_balance_as_of_utc", ColKind.INSTANT, true) +
            need(ColKind.MONEY, "currentBalance", "creditLimit", "originalPrincipal", "annualFeeAmount", "homePrice", "annualPropertyTax") +
            need(ColKind.MONEY, "annualHomeInsurance", "monthlyHoa", "monthlyPmi", "extraMonthlyPrincipal") +
            opt(ColKind.MONEY, "statementAmountDue", "monthlyPaymentAmount", "simplefinBalance") +
            Col("linkedBillId", "payment_bill_id", ColKind.REF, true) +
            Col("annualFeeLinkedBillId", "annual_fee_bill_id", ColKind.REF, true) +
            Col("linkedPropertyTaxBillId", "property_tax_bill_id", ColKind.REF, true) +
            Col("linkedHomeInsuranceBillId", "home_insurance_bill_id", ColKind.REF, true) +
            Col("linkedHoaBillId", "hoa_bill_id", ColKind.REF, true) +
            Col("linkedPmiBillId", "pmi_bill_id", ColKind.REF, true),
        BANK_ACCOUNT to need(ColKind.TEXT, "name") + Col("type", "account_type", ColKind.PLAIN) + opt(ColKind.MONEY, "balance", "availableBalance") +
            Col("balanceAsOf", "balance_as_of_utc", ColKind.INSTANT, true) + opt(ColKind.TEXT, "simplefinAccountKey"),
        BTC_WALLET to need(ColKind.TEXT, "name") + need(ColKind.PLAIN, "sats", "retirement") + opt(ColKind.TEXT, "notes") +
            // The server's to set. Not optional, so an empty one is never sent.
            need(ColKind.TEXT, "nomoxcelRef") + Col("nomoxcelAsOf", "nomoxcel_as_of_utc", ColKind.INSTANT),
        CASH_HOLDING to need(ColKind.TEXT, "name") + need(ColKind.MONEY, "amount") + opt(ColKind.TEXT, "notes"),
        GOAL to need(ColKind.TEXT, "name", "color") + need(ColKind.PLAIN, "category") +
            need(ColKind.MONEY, "targetAmount", "currentAmount", "monthlyContribution") + opt(ColKind.DATE, "targetDate") + opt(ColKind.TEXT, "notes"),
        MONTHLY_BUDGET to need(ColKind.TEXT, "periodMonth"),
        PAYCHECK_SETTINGS to need(ColKind.TEXT, "name") +
            need(ColKind.PLAIN, "payType", "standardHoursPerPeriod", "overtimeHours", "overtimeMultiplier", "payFrequency", "filingStatus", "allowances", "taxOverrides") +
            need(ColKind.MONEY, "hourlyRate", "annualSalary") + opt(ColKind.TEXT, "state", "county") +
            need(ColKind.LIST, "preTaxDeductions", "postTaxDeductions", "closedYears") + need(ColKind.PLACES, "directDeposits") +
            Col("firstPaydayOfYearMillis", "first_payday_of_year", ColKind.DATE, true),
        PAY_CHANGE to need(ColKind.DATE, "effectiveDate") + opt(ColKind.PLAIN, "payType", "standardHoursPerPeriod") +
            opt(ColKind.MONEY, "hourlyRate", "annualSalary") + opt(ColKind.TEXT, "note"),
        PAYCHECK to need(ColKind.DATE, "payDate") + need(ColKind.MONEY, "grossPay", "netPay") +
            opt(ColKind.MONEY, "totalTaxes", "totalPreTaxDeductions", "totalPostTaxDeductions") + opt(ColKind.PLAIN, "overtimeHours") + opt(ColKind.TEXT, "notes") +
            need(ColKind.LIST, "earnings", "taxes", "preTaxDeductions", "postTaxDeductions", "employerContributions") + need(ColKind.PLACES, "deposits") + need(ColKind.PLAIN, "autoGenerated", "bonus")
    )
}

// ---- Values ----

internal fun JsonElement?.text(): String? = (this as? JsonPrimitive)?.contentOrNull
internal fun JsonObject.str(key: String): String? = this[key].text()
internal fun JsonObject.isTrue(key: String): Boolean = (this[key] as? JsonPrimitive)?.booleanOrNull == true
internal fun JsonObject.objects(key: String): List<JsonObject> = (this[key] as? JsonArray).orEmpty().filterIsInstance<JsonObject>()

object Values {
    /** Dollars as the server keeps them, rounded half away from zero on the decimal digits. */
    fun toMoney(v: JsonElement?): String? = v.text()?.toBigDecimalOrNull()?.setScale(2, RoundingMode.HALF_UP)?.let {
        if (it.signum() == 0) "0.00" else it.toPlainString()
    }

    /** The calendar day a moment falls on here. The app uses 0 for "not set". */
    fun toDate(v: JsonElement?, zone: ZoneId = ZoneId.systemDefault()): String? =
        millis(v)?.let { Instant.ofEpochMilli(it).atZone(zone).toLocalDate().toString() }

    /** Midnight here on that day. */
    fun fromDate(v: String?, zone: ZoneId = ZoneId.systemDefault()): Long? =
        runCatching { LocalDate.parse(v).atStartOfDay(zone).toInstant().toEpochMilli() }.getOrNull()

    fun toInstant(v: JsonElement?): String? = millis(v)?.let { Instant.ofEpochMilli(it).toString() }
    fun fromInstant(v: String?): Long? = runCatching { Instant.parse(v).toEpochMilli() }.getOrNull()

    private fun millis(v: JsonElement?): Long? = v.text()?.toBigDecimalOrNull()?.toLong()?.takeIf { it != 0L }

    /** Equal as data: the order of keys, `80` or `80.0`, and a missing or a null field don't matter. */
    fun same(a: JsonElement?, b: JsonElement?): Boolean = norm(a) == norm(b)

    private fun norm(v: JsonElement?): Any? = when (v) {
        null, JsonNull -> null
        is JsonArray -> v.map(::norm)
        is JsonObject -> v.mapValues { norm(it.value) }.filterValues { it != null }
        is JsonPrimitive -> when {
            v.isString -> v.content
            v.booleanOrNull != null -> v.booleanOrNull
            else -> v.content.toBigDecimalOrNull()?.let { if (it.signum() == 0) BigDecimal.ZERO else it.stripTrailingZeros() } ?: v.content
        }
    }
}

/** [shown] is the id the app uses for a server row; [stored] is the server's id for one the app uses. */
interface Ids {
    fun shown(serverId: String): String
    fun stored(id: String): String?
}

/** An account the server doesn't have yet is left out: the name beside it still says where the money went. */
internal fun accountIds(list: JsonElement, id: (String) -> String?): JsonElement = (list as? JsonArray)?.map { d ->
    val own = (d as? JsonObject)?.str("accountId") ?: return@map d
    JsonObject(d - "accountId" + listOfNotNull(id(own)?.let { "accountId" to JsonPrimitive(it) }))
}?.let(::JsonArray) ?: list

/** A server row as the app's record, without its children. Empty values are left out, so the app's defaults apply. */
fun toApp(type: String, row: JsonObject, ids: Ids): Map<String, JsonElement> {
    val out = mutableMapOf<String, JsonElement>(
        "id" to JsonPrimitive(ids.shown(row.str("id")!!)),
        "createdAt" to JsonPrimitive(Values.fromInstant(row.str("created_utc")) ?: 0L),
        "updatedAt" to JsonPrimitive(Values.fromInstant(row.str("updated_utc")) ?: 0L)
    )
    for (c in RecordTypes.COLUMNS.getValue(type)) {
        val v = row[c.column]
        if (v == null || v is JsonNull) continue
        val app: JsonElement? = when (c.kind) {
            ColKind.MONEY -> v.text()?.toDoubleOrNull()?.let(::JsonPrimitive)
            ColKind.DATE -> Values.fromDate(v.text())?.let(::JsonPrimitive)
            ColKind.INSTANT -> Values.fromInstant(v.text())?.let(::JsonPrimitive)
            // A masked reference (`{"private": true}`) has no id to show.
            ColKind.REF -> v.text()?.let { JsonPrimitive(ids.shown(it)) }
            ColKind.PLACES -> accountIds(v, ids::shown)
            else -> v
        }
        if (app != null) out[c.key] = app
    }
    return out
}

/**
 * The columns for one of the app's records. A required field with no value is left out, so the server
 * keeps what it has. [waiting] collects links to records that aren't on the server yet, by column.
 */
fun toColumns(type: String, rec: JsonObject, ids: Ids, waiting: MutableMap<String, String>): MutableMap<String, JsonElement> {
    val cols = mutableMapOf<String, JsonElement>()
    for (c in RecordTypes.COLUMNS.getValue(type)) {
        val raw = rec[c.key]?.takeUnless { it is JsonNull }
        val v: JsonElement? = when (c.kind) {
            ColKind.MONEY -> Values.toMoney(raw)?.let(::JsonPrimitive)
            ColKind.DATE -> Values.toDate(raw)?.let(::JsonPrimitive)
            ColKind.INSTANT -> Values.toInstant(raw)?.let(::JsonPrimitive)
            ColKind.TEXT -> raw?.takeUnless { c.optional && it.text().isNullOrEmpty() }
            ColKind.LIST -> raw ?: JsonArray(emptyList())
            ColKind.PLAIN -> raw
            ColKind.PLACES -> raw?.let { accountIds(it, ids::stored) }
            ColKind.REF -> raw.text()?.takeIf { it.isNotEmpty() }?.let { id ->
                ids.stored(id)?.let(::JsonPrimitive) ?: run { waiting[c.column] = id; null }
            }
        }
        if (v != null) cols[c.column] = v else if (c.optional) cols[c.column] = JsonNull
    }
    return cols
}
