package com.fiatlife.app.data.server

import com.fiatlife.app.domain.model.HIDDEN_CATEGORY
import com.fiatlife.app.domain.model.LinkRole
import com.fiatlife.app.domain.model.SPLIT_CATEGORY
import com.fiatlife.app.domain.model.TRANSFER_CATEGORY
import com.fiatlife.app.domain.model.Txn
import com.fiatlife.app.domain.model.TxnLink
import com.fiatlife.app.domain.model.TxnPart
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.net.URLDecoder
import java.time.LocalDate
import java.time.YearMonth
import java.time.ZoneId

/** Bank transactions on the phone, against a real server. */
class BankFeedTest {
    private lateinit var server: TestServer
    private lateinit var owner: ServerHttp
    private val today: LocalDate = LocalDate.now(ZoneId.of("America/New_York"))
    private val month = YearMonth.from(today).toString()

    private class Saved(var text: String? = null) : AccountShelf {
        override fun read() = text
        override fun write(value: String): Boolean { text = value; return true }
    }

    private inner class App(val saved: Saved = Saved(), val bankShelf: BankText = BankText()) {
        var clock = 1_000_000_000L
        val store = RecordStore(MemoryShelf(), MemoryAttachments())
        val session = ServerSession(saved, store, allowHttp = true) { bankShelf.clear() }
        val bank = BankFeed(session, bankShelf) { clock }
        suspend fun signedIn(who: String = "sam") = apply { session.useAddress(server.url); session.signInWithPassword(who, TEST_PASSWORD); session.refresh(); bank.refresh() }
        suspend fun list() = bank.copy.first()?.transactions.orEmpty()
        suspend fun one(id: String): Txn = list().single { it.id == id }
    }

    private class BankText(var text: String? = null) : BankShelf {
        override fun read() = text
        override fun write(value: String) { text = value }
        override fun clear() { text = null }
    }

    @Before fun start() = runBlocking<Unit> {
        server = TestServer()
        owner = server.signIn()
        owner.send("POST", "/households/home/bank-accounts", json("name" to "Checking", "type" to "CHECKING", "visibility" to "household"))
    }
    @After fun stop() = server.close()

    private fun put(id: String, date: LocalDate, amount: String, payee: String) = server.insert(
        """INSERT INTO bank_transactions(id,household_id,account_type,account_id,external_id,date,pending,amount,description,payee,memo,merchant,created_utc)
           SELECT '$id', household_id, 'bank_account', id, '$id', '$date', 0, '$amount', upper('$payee'), '$payee', '', lower('$payee'), '2026-01-01T00:00:00.000Z' FROM bank_accounts;"""
    )

    @Test fun `what was fetched stays on the phone, for this person only`() = runBlocking<Unit> {
        put("t1", today, "-12.50", "Corner Market")
        put("old", today.withDayOfMonth(1).minusMonths(2), "-3.00", "Corner Market")
        val app = App().signedIn()
        assertEquals(listOf("t1"), app.list().map { it.id })
        assertEquals(-12.5, app.one("t1").amount, 0.0)
        assertEquals("Corner Market", app.one("t1").name)
        assertTrue(app.one("t1").needsLook)
        assertEquals(listOf("old"), app.bank.month(YearMonth.from(today).minusMonths(2)).map { it.id })

        // Opened again without a connection.
        val again = App(app.saved, app.bankShelf)
        again.bank.open()
        assertEquals(listOf("t1"), again.list().map { it.id })
        // Fetched minutes ago: left alone until asked.
        put("t2", today, "-1.00", "Bean Cafe")
        app.bank.refresh(force = false)
        assertEquals(1, app.list().size)
        app.clock += 6 * 60_000
        app.bank.refresh(force = false)
        assertEquals(2, app.list().size)

        app.session.signOut()
        assertNull(app.bankShelf.text)
        assertNull(app.bank.copy.first())
    }

    @Test fun `sorting one, a rule for its merchant, and a split`() = runBlocking<Unit> {
        put("t1", today, "-12.50", "Corner Market"); put("t2", today, "-7.50", "Corner Market"); put("t3", today, "-30.00", "Big Box")
        val app = App().signedIn()
        app.bank.categorize(app.one("t1"), "DINING")
        assertEquals("DINING" to "person", app.one("t1").let { it.category to it.source })
        assertNull(app.one("t2").category)
        // The rule sorts the rest, and the one a person had set follows.
        app.bank.categorize(app.one("t1"), "GROCERIES", always = true)
        assertEquals(listOf("GROCERIES", "GROCERIES"), listOf("t1", "t2").map { app.one(it).category })
        assertEquals("rule", app.one("t2").source)
        assertEquals(20.0, app.bank.copy.first()!!.spent(month).getValue("GROCERIES"), 0.0)

        app.bank.split("t3", listOf(TxnPart("SHOPPING", 10.1), TxnPart("GROCERIES", 19.9)))
        assertEquals(SPLIT_CATEGORY, app.one("t3").category)
        assertEquals(listOf(TxnPart("SHOPPING", 10.1), TxnPart("GROCERIES", 19.9)), app.one("t3").splits)
        assertEquals(39.9, app.bank.copy.first()!!.spent(month).getValue("GROCERIES"), 0.0)
        app.bank.split("t3", emptyList())
        assertNull(app.one("t3").splits)
        app.bank.categorize(app.one("t3"), HIDDEN_CATEGORY)
        assertFalse(app.one("t3").needsLook)
    }

    @Test fun `a bill it looks to have paid is marked paid only when a person says so`() = runBlocking<Unit> {
        val bill = owner.send("POST", "/households/home/bills", json(
            "name" to "Acme Power", "amount" to "118.20", "frequency" to "MONTHLY", "due_day" to today.dayOfMonth, "subcategory" to "ELECTRIC", "visibility" to "household"
        )) as JsonObject
        put("t1", today, "-118.20", "Acme Power")
        val app = App().signedIn()
        assertEquals("Acme Power", app.one("t1").suggestedBillName)
        app.bank.setBill("t1", app.one("t1").suggestedBillId)
        assertEquals(bill.str("id"), app.one("t1").billId)
        assertFalse(app.one("t1").needsLook)
    }

    @Test fun `a bill picked by hand is learned, takes its new price, and can be taken back`() = runBlocking<Unit> {
        val bill = owner.send("POST", "/households/home/bills", json(
            "name" to "Films", "amount" to "25", "frequency" to "MONTHLY", "due_day" to today.dayOfMonth, "subcategory" to "STREAMING", "visibility" to "household"
        )) as JsonObject
        put("t1", today, "-30.00", "Streamco")
        val app = App().signedIn()
        assertNull(app.one("t1").suggestedBillId)
        assertTrue(app.one("t1").canPayBill)
        app.bank.setBill("t1", bill.str("id"))
        app.one("t1").let {
            assertEquals(listOf(true, false, true), listOf(it.marksNext, it.billAuto, it.needsLook))
            assertEquals(25.0, it.oldPrice!!, 0.0)
        }
        app.bank.setPrice("t1", true)
        assertNull(app.one("t1").oldPrice)
        assertEquals("30.00", (owner.send("GET", "/households/home/bills/${bill.str("id")}", null) as JsonObject).str("amount"))
        app.bank.setBill("t1", null)
        app.one("t1").let { assertEquals(listOf(null, false), listOf(it.billId, it.marksNext)) }
    }

    @Test fun `a payment is linked to CypherLog, by hand and for its merchant`() = runBlocking<Unit> {
        val acme = "cypherlog:company:0190a000-0000-7000-8000-000000000001"
        val clinic = "cypherlog:company:0190a000-0000-7000-8000-000000000002"
        val deck = "cypherlog:project:0190a000-0000-7000-8000-000000000003"
        fun named(ref: String, name: String, visibility: String) = """{"ref":"$ref","type":"${ref.split(":")[1]}","name":"$name","detail":null,"visibility":"$visibility","url":null}"""
        val names = listOf(named(acme, "Acme Plumbing", "household"), named(clinic, "Clinic", "private"), named(deck, "Deck", "household"))
        val cypherlog = StandIn { path, key ->
            val q = path.substringAfter("?", "").split("&").associate { it.substringBefore("=") to URLDecoder.decode(it.substringAfter("="), "UTF-8") }
            val refs = q["refs"]?.split(",")
            val found = names.filter { n -> refs?.any { it in n } ?: ("\"type\":\"${q["type"]}\"" in n && n.contains(q["q"].orEmpty(), ignoreCase = true)) }
            """{"targets":[${found.joinToString(",")}]}""".takeIf { key == "Bearer sams" }
        }
        server.close()
        server = TestServer(env = mapOf("FIATLIFE_PEER_CYPHERLOG_URL" to "http://127.0.0.1:${cypherlog.port}", "FIATLIFE_OUTBOUND_ALLOW" to "127.0.0.1"))
        owner = server.signIn()
        owner.send("POST", "/households/home/bank-accounts", json("name" to "Checking", "type" to "CHECKING", "visibility" to "household"))
        put("t1", today, "-12.50", "Acme"); put("t2", today, "-7.50", "Acme")
        val app = App().signedIn()
        assertFalse(app.bank.copy.first()!!.cypherLog)
        assertEquals("not_connected", app.bank.targets(LinkRole.PROJECT, "").status)

        owner.send("POST", "/me/peer-tokens", json("app" to "cypherlog", "token" to "sams"))
        app.bank.refresh()
        assertTrue(app.bank.copy.first()!!.cypherLog)
        assertEquals(listOf("Acme Plumbing" to true, "Clinic" to false), app.bank.targets(LinkRole.BUSINESS, "").list.map { it.name to it.shared })
        assertEquals(listOf("Acme Plumbing"), app.bank.targets(LinkRole.BUSINESS, "acme pl").list.map { it.name })

        app.bank.link(app.one("t1"), LinkRole.PROJECT, deck)
        assertEquals(TxnLink(deck, "Deck", null, false), app.one("t1").project)
        app.bank.link(app.one("t1"), LinkRole.BUSINESS, acme, always = true)
        assertEquals(listOf(true, true), listOf("t1", "t2").map { app.one(it).business?.automatic })
        assertEquals("Deck", app.one("t1").project?.name)
        assertTrue(app.one("t1").accountShared)
        app.bank.link(app.one("t2"), LinkRole.BUSINESS, null)
        assertNull(app.one("t2").business)
        // Private in CypherLog, on an account the household shares.
        assertEquals(400, assertThrows(ApiError::class.java) { runBlocking { app.bank.link(app.one("t2"), LinkRole.BUSINESS, clinic) } }.status)

        cypherlog.close()
        app.bank.refresh()
        assertEquals(TxnLink(deck, null, null, false), app.one("t1").project)
        assertEquals("unavailable", app.bank.targets(LinkRole.PROJECT, "").status)
        assertEquals(409, assertThrows(ApiError::class.java) { runBlocking { app.bank.link(app.one("t2"), LinkRole.BUSINESS, acme) } }.status)
        assertFalse(app.one("t1").copy(category = TRANSFER_CATEGORY).canLink)
        assertTrue(app.one("t1").copy(category = HIDDEN_CATEGORY).canLink)
    }

    @Test fun `without a connection nothing is changed and the copy stays`() = runBlocking<Unit> {
        put("t1", today, "-12.50", "Corner Market")
        val app = App().signedIn()
        val t = app.one("t1")
        server.close()
        assertThrows(Unreachable::class.java) { runBlocking { app.bank.categorize(t, "DINING") } }
        assertThrows(Unreachable::class.java) { runBlocking { app.bank.refresh() } }
        assertNotNull(app.bank.copy.first())
        assertNull(app.one("t1").category)
    }
}
