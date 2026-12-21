package com.fiatlife.app.domain.model

import com.fiatlife.app.data.server.Ids
import com.fiatlife.app.data.server.RecordTypes
import com.fiatlife.app.data.server.Values
import com.fiatlife.app.data.server.decodeRecord
import com.fiatlife.app.data.server.toApp
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.util.Locale

/** The answers every FiatLife program is held to (`docs/vectors/`, SCHEMA §6.1), given to this app's own sums. */
class VectorsTest {
    private val ids = object : Ids { override fun shown(serverId: String) = serverId; override fun stored(id: String) = id }
    private fun read(name: String) = Json.parseToJsonElement(File("docs/vectors/$name").readText()).jsonObject.getValue("cases").jsonArray.map { it.jsonObject }
    private fun JsonObject.s(k: String) = (this[k] as? JsonPrimitive)?.contentOrNull
    private fun <T> record(type: String, id: String, row: JsonObject): T = decodeRecord(type, JsonObject(toApp(type, JsonObject(row + mapOf("id" to JsonPrimitive(id), "name" to JsonPrimitive(id))), ids)))
    /** Some time into the day, as the app is used. */
    private fun noon(day: String) = Values.fromDate(day)!! + 12 * 3600_000
    private fun day(ms: Long) = Values.toDate(JsonPrimitive(ms))

    private val cases by lazy { read("bill_schedule.json") }
    private fun check(rule: String?) {
        val list = cases.filter { it.s("rule") == rule }
        assertTrue(list.isNotEmpty())
        val bad = list.mapNotNull { c ->
            val bill = record<Bill>(RecordTypes.BILL, "b", c.getValue("bill").jsonObject).copy(
                createdAt = Values.fromDate(c.s("added") ?: "2025-01-01")!!,
                paymentHistory = c.getValue("payments").jsonArray.map { it.jsonObject }.map { BillPayment(Values.fromDate(it.s("paid_date"))!!, it.s("amount")!!.toDouble()) }
            )
            val got = bill.nextDueDateMillis(noon(c.s("today")!!))?.let(::day)
            if (got == c.s("next_due_date")) null else "${c.s("name")}: got $got, want ${c.s("next_due_date")}"
        }
        assertEquals("${bad.size} of ${list.size} disagree", "", bad.take(5).joinToString("\n"))
    }

    @Test fun `has every kind of case`() {
        assertTrue(cases.size >= 500)
        assertEquals(setOf(null, "month_end", "weekly_without_a_date", "months_without_a_date", "never_due_before_added"), cases.map { it.s("rule") }.toSet())
    }
    @Test fun `due dates the old apps agreed on`() = check(null)
    @Test fun `due dates at the end of a month`() = check("month_end")
    @Test fun `weekly bills without a date`() = check("weekly_without_a_date")
    @Test fun `bills every few months without a date`() = check("months_without_a_date")
    @Test fun `a new monthly or yearly bill isn't due before it was added`() = check("never_due_before_added")

    private fun bill(frequency: BillFrequency = BillFrequency.MONTHLY, dueDay: Int = 31, added: String = "2026-01-10") =
        Bill(id = "b", name = "b", amount = 10.0, frequency = frequency, dueDay = dueDay, createdAt = Values.fromDate(added)!!)
    private fun months(b: Bill) = (1..12).map { b.dueOccurrencesInMonth(Values.fromDate("2026-%02d-01".format(it))!!) }

    @Test fun `a bill on the 31st is due once in every month of the year`() =
        assertEquals(List(12) { 1 }, months(bill().copy(initialPurchaseDateMillis = Values.fromDate("2025-10-31"))))
    @Test fun `a quarterly bill with no dates is due four times a year, counted from the day it was added`() {
        assertEquals(listOf(1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0), months(bill(BillFrequency.QUARTERLY, 15)))
        assertEquals("and not before it was added", 0, months(bill(BillFrequency.QUARTERLY, 15, "2026-04-02"))[0])
    }
    @Test fun `a monthly bill counts in the totals from the month it was added`() =
        assertEquals(List(12) { 1 }, months(bill(BillFrequency.MONTHLY, 5, "2026-01-10")))
    @Test fun `a new weekly bill isn't past due before its first due day, and is after it`() {
        assertFalse(bill(BillFrequency.WEEKLY, 15).isPastDue(noon("2026-01-12")))
        assertTrue(bill(BillFrequency.WEEKLY, 15).isPastDue(noon("2026-01-17")))
    }
    @Test fun `last month's bill for the 31st, unpaid, is past due on the 1st`() = assertTrue(bill().isPastDue(noon("2026-03-01")))

    @Test fun `net worth`() {
        val all = read("net_worth.json")
        assertTrue(all.size >= 40)
        fun usd(n: Double?) = String.format(Locale.US, "%.2f", n ?: 0.0).replace(Regex("^-0.00$"), "0.00")
        for (c in all) {
            fun <T> list(key: String, type: String) = (c.getValue(key) as JsonArray).mapIndexed { i, r -> record<T>(type, "$i", r.jsonObject) }
            val n = computeNetWorth(list("bank_accounts", RecordTypes.BANK_ACCOUNT), list("btc_wallets", RecordTypes.BTC_WALLET), c.s("btc_usd")?.toDouble(), list("credit_accounts", RecordTypes.CREDIT_ACCOUNT), list("cash_holdings", RecordTypes.CASH_HOLDING))
            val got = mapOf("cash" to usd(n.cash), "physical_cash" to usd(n.physicalCash), "invested" to usd(n.invested), "bitcoin_sats" to "${n.bitcoinSats}", "home_value" to usd(n.homeValue),
                "mortgage_debt" to usd(n.mortgageDebt), "other_debt" to usd(n.otherDebt), "assets" to usd(n.assets), "debt" to usd(n.debt), "total" to usd(n.total))
            val want = c.getValue("expect").jsonObject.filterKeys { it in got }.mapValues { if (it.value is JsonNull) "0.00" else it.value.jsonPrimitive.content }
            assertEquals(c.s("name"), want, got.toSortedMap().toMap().filterKeys { it in want })
        }
    }
}
