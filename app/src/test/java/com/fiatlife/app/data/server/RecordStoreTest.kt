package com.fiatlife.app.data.server

import com.fiatlife.app.domain.model.*
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonPrimitive
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import java.util.UUID

/** Two phones and a real server. */
class RecordStoreTest {
    private lateinit var server: TestServer
    private lateinit var sam: Phone
    private lateinit var alex: Phone

    @Before fun start() = runBlocking<Unit> {
        server = TestServer()
        val owner = server.signIn()
        sam = Phone(owner).enter()
        alex = Phone(server.join(owner, "alex")).enter()
    }
    @After fun stop() = server.close()

    private fun id() = UUID.randomUUID().toString()
    private fun day(s: String) = Values.fromDate(s)!!
    private suspend fun Phone.bills() = store.all<Bill>(RecordTypes.BILL)
    private suspend fun Phone.bill() = bills().single()
    private suspend fun both() { sam.sync(); alex.sync(); sam.sync() }
    private suspend fun shared(bill: Bill = Bill(id = id(), name = "Power", amount = 80.0, dueDay = 5)): Bill {
        sam.store.save(RecordTypes.BILL, bill); both(); assertEquals(emptyMap<Key, Edit>(), sam.waiting); return bill
    }

    @Test fun `every kind of record gets to the other phone as it was`() = runBlocking<Unit> {
        val company = Biller(id(), "Grid Co", "grid co"); val bank = BankAccount(id(), "Checking", "CHECKING", 120.55)
        val card = CreditAccount(id = id(), name = "Card", type = CreditAccountType.CREDIT_CARD, currentBalance = 10.1, creditLimit = 500.0, dueDay = 3)
        val bill = Bill(id = id(), name = "Power", amount = 80.1, subcategory = BillSubcategory.entries.first(), dueDay = 31, notes = "n", linkedBillerId = company.id,
            payFromBankAccountId = bank.id, linkedCreditAccountId = card.id, initialPurchaseDateMillis = day("2026-01-31"), coverage = "partial", coveredAmount = 20.0, coveredBy = "Mum",
            paymentHistory = listOf(BillPayment(day("2026-11-30"), 80.1), BillPayment(day("2026-10-31"), 79.0)), isPaid = true, lastPaidDate = day("2026-11-30"))
        val s = sam.store
        s.save(RecordTypes.BILL, bill) // before what it links to
        s.save(RecordTypes.CREDIT_ACCOUNT, card.copy(linkedBillId = bill.id)); s.save(RecordTypes.BANK_ACCOUNT, bank); s.save(RecordTypes.COMPANY, company.copy(linkedBillId = bill.id))
        s.save(RecordTypes.BTC_WALLET, BitcoinWallet(id(), "Cold", 123_456_789, "", true)); s.save(RecordTypes.CASH_HOLDING, PhysicalCash(id(), "Safe", 1000.01))
        s.save(RecordTypes.GOAL, FinancialGoal(id(), "Trip", GoalCategory.VACATION, 5000.0, 10.0, 100.0, day("2027-06-01")))
        s.save(RecordTypes.PAYCHECK_SETTINGS, SalaryConfig(id = id(), hourlyRate = 40.0, preTaxDeductions = listOf(Deduction("d", "401k", 5.0, isPercentage = true)),
            payRateHistory = listOf(PayRateChange("raise-1", day("2026-03-01"), hourlyRate = 38.0)), paycheckLog = listOf(PaycheckLogEntry("pay-1", day("2026-11-27"), 3200.0, 2400.0, taxes = listOf(PaycheckLineItem(label = "FITW", amount = 300.0))))))
        s.save(RecordTypes.MONTHLY_BUDGET, setCategoryBudget(defaultBudgetConfig(), "GROCERIES", BudgetCategoryKind.VARIABLE, 400.0, 25.5))
        s.saveSettings(mapOf("billRemindersEnabled" to JsonPrimitive(true)))

        both()
        assertEquals("nothing left to send", emptyMap<Key, Edit>(), sam.waiting)
        val got = alex.bill()
        assertEquals(bill.copy(id = got.id, createdAt = got.createdAt, updatedAt = got.updatedAt, linkedBillerId = got.linkedBillerId, payFromBankAccountId = got.payFromBankAccountId, linkedCreditAccountId = got.linkedCreditAccountId, paymentHistory = bill.paymentHistory.reversed(), category = got.category), got)
        assertEquals(alex.store.all<Biller>(RecordTypes.COMPANY).single().let { it.id to it.linkedBillId }, got.linkedBillerId to got.id)
        assertEquals(alex.store.all<CreditAccount>(RecordTypes.CREDIT_ACCOUNT).single().let { it.id to it.linkedBillId }, got.linkedCreditAccountId to got.id)
        assertEquals(120.55, alex.store.get<BankAccount>(RecordTypes.BANK_ACCOUNT, got.payFromBankAccountId!!)!!.balance!!, 0.0)
        assertEquals(123_456_789L, alex.store.all<BitcoinWallet>(RecordTypes.BTC_WALLET).single().sats)
        assertEquals(1000.01, alex.store.all<PhysicalCash>(RecordTypes.CASH_HOLDING).single().amount, 0.0)
        assertEquals(day("2027-06-01"), alex.store.all<FinancialGoal>(RecordTypes.GOAL).single().targetDate)
        assertEquals(400.0 to 25.5, getCategoryBudget(alex.store.all<BudgetConfig>(RecordTypes.MONTHLY_BUDGET).single(), "GROCERIES")!!.let { it.target to it.manualSpent })
        val pay = alex.store.all<SalaryConfig>(RecordTypes.PAYCHECK_SETTINGS).single()
        assertEquals(listOf("raise-1", "pay-1"), listOf(pay.payRateHistory.single().id, pay.paycheckLog.single().id))
        assertEquals("the phone that made it keeps its own ids", bill.id to company.id, sam.bill().let { it.id to it.linkedBillerId })
        // Nothing to say means nothing said.
        sam.sent.clear(); sam.store.save(RecordTypes.BILL, sam.bill()); sam.sync(); assertEquals(emptyList<String>(), sam.sent)
    }

    @Test fun `where a paycheck went names the account on both phones, even one made just before`() = runBlocking<Unit> {
        val wallet = BitcoinWallet(id(), "River", 5)
        val split = listOf(DirectDeposit("r", "River", amount = 500.0, goesTo = "BITCOIN", accountId = wallet.id))
        val log = listOf(PaycheckLogEntry("pay-1", day("2026-11-27"), 3200.0, 2400.0, deposits = listOf(PaycheckDeposit("r", "River", 500.0, "BITCOIN", wallet.id))), PaycheckLogEntry("pay-2", day("2026-11-13"), 3200.0, 2400.0))
        sam.store.save(RecordTypes.BTC_WALLET, wallet); sam.sync()
        sam.store.save(RecordTypes.PAYCHECK_SETTINGS, SalaryConfig(id = id(), hourlyRate = 40.0, directDeposits = split, paycheckLog = log))
        both()
        assertEquals(emptyMap<Key, Edit>(), sam.waiting)
        val theirs = alex.store.all<BitcoinWallet>(RecordTypes.BTC_WALLET).single().id
        val pay = alex.store.all<SalaryConfig>(RecordTypes.PAYCHECK_SETTINGS).single()
        assertNotEquals(wallet.id, theirs)
        assertEquals(theirs, pay.directDeposits.single().accountId)
        assertEquals(listOf(theirs), pay.paycheckLog.first { it.id == "pay-1" }.deposits.orEmpty().map { it.accountId })
        val mine = sam.store.all<SalaryConfig>(RecordTypes.PAYCHECK_SETTINGS).single()
        assertEquals("the phone that made it keeps its own ids", listOf(wallet.id, wallet.id), listOf(mine.directDeposits.single().accountId, mine.paycheckLog.first { it.id == "pay-1" }.deposits!!.single().accountId))
        assertFalse(pay.paycheckLog.first { it.id == "pay-2" }.depositsRecorded)
        sam.sent.clear(); sam.store.save(RecordTypes.PAYCHECK_SETTINGS, mine, mine); sam.sync(); assertEquals(emptyList<String>(), sam.sent)
    }

    @Test fun `a wallet that follows NoMoXcel keeps its amount and says where it is from`() = runBlocking<Unit> {
        val ref = "nomoxcel:wallet:" + id()
        val coins = StandIn { _, key ->
            """{"wallets":[{"ref":"$ref","name":"Cold","visibility":"household","archived":false,"held_sats":5000000,"shared_sats":5000000,"url":"https://coins.example/app/home"}]}""".takeIf { key == "Bearer sams" }
        }
        try {
            TestServer(env = mapOf("FIATLIFE_PEER_NOMOXCEL_URL" to "http://127.0.0.1:${coins.port}", "FIATLIFE_OUTBOUND_ALLOW" to "127.0.0.1")).use { server ->
                val owner = server.signIn()
                val phone = Phone(owner).enter()
                suspend fun wallet() = phone.store.all<BitcoinWallet>(RecordTypes.BTC_WALLET).single()
                phone.store.save(RecordTypes.BTC_WALLET, BitcoinWallet(id(), "Cold", 7)); phone.sync()
                assertNull(wallet().nomoxcelRef)
                owner.send("POST", "/me/peer-tokens", json("app" to "nomoxcel", "token" to "sams"))
                val row = (owner.send("GET", "/households/home/btc-wallets", null) as kotlinx.serialization.json.JsonObject).values.filterIsInstance<kotlinx.serialization.json.JsonArray>().first().first() as kotlinx.serialization.json.JsonObject
                owner.send("PUT", "/households/home/btc-wallets/${row.str("id")}/nomoxcel", json("ref" to ref)); phone.sync()
                assertEquals(5_000_000L to ref, wallet().let { it.sats to it.nomoxcelRef }); assertTrue(wallet().nomoxcelAsOf!! > 0)
                // Its name is still the person's to change.
                phone.store.save(RecordTypes.BTC_WALLET, wallet().copy(name = "Ours"), wallet()); phone.sync()
                assertEquals(emptyMap<Key, Edit>(), phone.waiting); assertEquals("Ours" to 5_000_000L, wallet().let { it.name to it.sats })
            }
        } finally { coins.close() }
    }

    @Test fun `offline changes show at once, survive the app being killed, and arrive later`() = runBlocking<Unit> {
        val bill = shared()
        sam.before = { _, _ -> throw Unreachable(Unreachable.Reason.OFFLINE) }
        sam.store.save(RecordTypes.BILL, sam.bill().copy(amount = 90.0))
        sam.store.save(RecordTypes.GOAL, FinancialGoal("goal-1", "Trip"))
        assertThrows(Unreachable::class.java) { runBlocking { sam.sync() } }
        assertEquals(90.0, sam.bill().amount, 0.0)
        sam = sam.restarted()
        assertEquals(90.0 to "Trip", sam.bill().amount to sam.store.get<FinancialGoal>(RecordTypes.GOAL, "goal-1")!!.name)
        both()
        assertEquals(90.0, alex.bill().amount, 0.0); assertEquals(1, alex.store.all<FinancialGoal>(RecordTypes.GOAL).size)
        assertEquals(bill.id, sam.bill().id)
    }

    @Test fun `a lost answer doesn't make a second record or a false clash`() = runBlocking<Unit> {
        sam.dropAnswer = { m, _ -> m != "GET" }
        sam.store.save(RecordTypes.BILL, Bill(id = "b", name = "Power", amount = 80.0))
        assertThrows(Unreachable::class.java) { runBlocking { sam.sync() } }
        sam = sam.restarted(); sam.sync()
        assertEquals(1, sam.bills().size); assertEquals("b", sam.bill().id)
        // The same for a change, and one more made before the answer to the first was known.
        sam.dropAnswer = { m, _ -> m != "GET" }
        sam.store.save(RecordTypes.BILL, sam.bill().copy(amount = 90.0))
        assertThrows(Unreachable::class.java) { runBlocking { sam.sync() } }
        sam.store.save(RecordTypes.BILL, sam.bill().copy(amount = 95.0))
        sam.dropAnswer = { _, _ -> false }
        both()
        assertEquals(emptyMap<Key, Edit>(), sam.waiting); assertEquals(95.0, alex.bill().amount, 0.0)
        // Made, its answer lost, then deleted here: it must not stay on the server.
        sam.dropAnswer = { m, _ -> m == "POST" }
        sam.store.save(RecordTypes.GOAL, FinancialGoal("g", "Trip")); assertThrows(Unreachable::class.java) { runBlocking { sam.sync() } }
        sam.store.delete(RecordTypes.GOAL, "g"); sam.dropAnswer = { _, _ -> false }; both()
        assertEquals(0, alex.store.all<FinancialGoal>(RecordTypes.GOAL).size); assertEquals(0, sam.waiting.size)
    }

    @Test fun `edits to different fields both hold`() = runBlocking<Unit> {
        shared()
        sam.store.save(RecordTypes.BILL, sam.bill().copy(amount = 90.0)); alex.store.save(RecordTypes.BILL, alex.bill().copy(notes = "meter 7"))
        both(); alex.sync()
        for (p in listOf(sam, alex)) assertEquals(90.0 to "meter 7", p.bill().let { it.amount to it.notes })
    }

    @Test fun `the same field changed twice waits for a choice, and loses neither`() = runBlocking<Unit> {
        shared()
        val key = Key(RecordTypes.BILL, sam.bill().id)
        for (mine in listOf(true, false)) {
            alex.store.save(RecordTypes.BILL, alex.bill().copy(amount = 70.0 + if (mine) 0 else 1)); alex.sync()
            sam.store.save(RecordTypes.BILL, sam.bill().copy(amount = 90.0 + if (mine) 0 else 1, notes = "mine $mine")); sam.sync()
            val stuck = sam.waiting.getValue(key)
            assertEquals(Stuck.CLASH to listOf("amount"), stuck.stuck to stuck.clashing)
            assertEquals("theirs", if (mine) "70.00" else "71.00", sam.store.ledger.value.rows.getValue(key).str("amount"))
            assertEquals("mine", if (mine) "90.00" else "91.00", stuck.want["amount"].text())
            assertEquals("not sent over theirs", if (mine) 70.0 else 71.0, alex.bill().amount, 0.0)
            sam.store.settle(key, mine); both(); alex.sync()
            for (p in listOf(sam, alex)) assertEquals((if (mine) 90.0 else 71.0) to "mine $mine", p.bill().let { it.amount to it.notes })
        }
    }

    @Test fun `a clash found while sending is caught too`() = runBlocking<Unit> {
        shared()
        sam.store.save(RecordTypes.BILL, sam.bill().copy(amount = 90.0))
        var once = true
        sam.before = { m, _ -> if (m == "PATCH" && once) { once = false; alex.store.save(RecordTypes.BILL, alex.bill().copy(amount = 70.0, notes = "x")); alex.sync() } }
        sam.sync()
        assertEquals(Stuck.CLASH, sam.waiting.values.single().stuck); assertEquals(70.0, alex.bill().amount, 0.0)
    }

    @Test fun `a form left open doesn't undo what arrived meanwhile`() = runBlocking<Unit> {
        shared()
        val form = sam.bill()
        alex.store.save(RecordTypes.BILL, alex.bill().copy(notes = "meter 7", paymentHistory = listOf(BillPayment(day("2026-12-05"), 80.0)))); alex.sync(); sam.sync()
        sam.store.save(RecordTypes.BILL, form.copy(amount = 90.0), was = form); both()
        assertEquals(Triple(90.0, "meter 7", 1), alex.bill().let { Triple(it.amount, it.notes, it.paymentHistory.size) })
    }

    @Test fun `deleting and editing at once asks, and can bring it back`() = runBlocking<Unit> {
        shared(Bill(id = "b", name = "Power", amount = 80.0, paymentHistory = listOf(BillPayment(day("2026-12-05"), 80.0))))
        val key = Key(RecordTypes.BILL, "b")
        // Alex changed it, Sam deleted it.
        alex.store.save(RecordTypes.BILL, alex.bill().copy(amount = 70.0)); alex.sync()
        sam.store.delete(RecordTypes.BILL, "b"); assertEquals(0, sam.bills().size); sam.sync()
        assertEquals(Stuck.CHANGED_THERE, sam.waiting.getValue(key).stuck)
        sam.store.settle(key, false); assertEquals(70.0, sam.bill().amount, 0.0)
        // Alex changes it after Sam has deleted it.
        alex.store.save(RecordTypes.BILL, alex.bill().copy(amount = 60.0))
        sam.store.delete(RecordTypes.BILL, "b"); sam.sync(); alex.sync()
        assertEquals(0, alex.bills().size)
        val theirs = alex.waiting.entries.single(); assertEquals(Stuck.DELETED_THERE to "Power", theirs.value.stuck to theirs.value.last!!.str("name"))
        alex.store.settle(theirs.key, false); assertEquals(0, alex.waiting.size)
    }

    @Test fun `the owner can bring back a deleted record they had changed`() = runBlocking<Unit> {
        val key = Key(RecordTypes.BILL, "b")
        shared(Bill(id = "b", name = "Power", amount = 80.0, paymentHistory = listOf(BillPayment(day("2026-12-05"), 80.0))))
        val web = Phone(server.signIn()).enter(); web.sync()
        sam.store.save(RecordTypes.BILL, sam.bill().copy(amount = 60.0))
        web.store.delete(RecordTypes.BILL, web.bill().id); web.sync(); sam.sync()
        assertEquals(Stuck.DELETED_THERE, sam.waiting.getValue(key).stuck)
        sam.keepMine(key); alex.sync()
        assertEquals(60.0 to 1, alex.bill().let { it.amount to it.paymentHistory.size }); assertEquals(0, sam.waiting.size)
    }

    @Test fun `a bill both people paid is not paid twice without asking`() = runBlocking<Unit> {
        shared()
        fun paid(b: Bill, on: String) = b.copy(isPaid = true, lastPaidDate = day(on), paymentHistory = b.paymentHistory + BillPayment(day(on), 80.0))
        alex.store.save(RecordTypes.BILL, paid(alex.bill(), "2026-12-04")); alex.sync()
        sam.store.save(RecordTypes.BILL, paid(sam.bill(), "2026-12-05")); sam.sync()
        val payment = sam.waiting.entries.single { it.key.type == RecordTypes.BILL_PAYMENT }
        assertEquals(Stuck.PAID_THERE, payment.value.stuck); assertEquals(1, alex.bill().paymentHistory.size)
        // The bill's own paid date clashes as well; the other person's stands.
        for (k in sam.waiting.keys) sam.store.settle(k, false)
        both()
        assertEquals(listOf(day("2026-12-04")), sam.bill().paymentHistory.map { it.date }); assertEquals(0, sam.waiting.size)
        // Two payments made here in a row are both wanted.
        sam.store.save(RecordTypes.BILL, paid(sam.bill(), "2026-12-06")); sam.store.save(RecordTypes.BILL, paid(sam.bill(), "2026-12-07")); both(); alex.sync()
        assertEquals(3, alex.bill().paymentHistory.size); assertEquals(0, sam.waiting.size)
    }

    @Test fun `both people's budget edits add up`() = runBlocking<Unit> {
        fun spend(b: BudgetConfig?, key: String, target: Double?, spent: Double) = (b ?: defaultBudgetConfig()).let { setCategoryBudget(it, key, BudgetCategoryKind.VARIABLE, target, (getCategoryBudget(it, key)?.manualSpent ?: 0.0) + spent) }
        suspend fun Phone.budget() = store.all<BudgetConfig>(RecordTypes.MONTHLY_BUDGET).singleOrNull()
        // Each starts one before knowing of the other's.
        sam.store.save(RecordTypes.MONTHLY_BUDGET, spend(null, "GROCERIES", 400.0, 25.0)); alex.store.save(RecordTypes.MONTHLY_BUDGET, spend(null, "GROCERIES", null, 10.0))
        both(); alex.sync()
        for (p in listOf(sam, alex)) assertEquals(400.0 to 35.0, getCategoryBudget(p.budget()!!, "GROCERIES")!!.let { it.target to it.manualSpent })
        sam.store.save(RecordTypes.MONTHLY_BUDGET, spend(sam.budget(), "DINING", 100.0, 5.0)); alex.store.save(RecordTypes.MONTHLY_BUDGET, spend(alex.budget(), "GROCERIES", null, 1.25))
        both(); alex.sync()
        for (p in listOf(sam, alex)) assertEquals(listOf(36.25, 5.0), listOf("GROCERIES", "DINING").map { getCategoryBudget(p.budget()!!, it)!!.manualSpent })
        assertEquals(0, sam.waiting.size + alex.waiting.size)
    }

    @Test fun `a refused record waits with the reason, and the rest still goes`() = runBlocking<Unit> {
        sam.store.save(RecordTypes.BILL, Bill(id = "bad", name = "", amount = 1.0)); sam.store.save(RecordTypes.GOAL, FinancialGoal("g", "Trip"))
        sam.sync(); alex.sync()
        assertEquals(Stuck.REFUSED, sam.waiting.getValue(Key(RecordTypes.BILL, "bad")).stuck); assertEquals(1, alex.store.all<FinancialGoal>(RecordTypes.GOAL).size)
        sam.store.save(RecordTypes.BILL, sam.bill().copy(name = "Power")); sam.store.settle(Key(RecordTypes.BILL, "bad"), true); both()
        assertEquals("Power", alex.bill().name)
    }

    @Test fun `raises and paychecks are edited and removed one by one`() = runBlocking<Unit> {
        fun entry(i: String, net: Double) = PaycheckLogEntry(i, day("2026-11-27"), 3200.0, net)
        sam.store.save(RecordTypes.PAYCHECK_SETTINGS, SalaryConfig(hourlyRate = 40.0, paycheckLog = listOf(entry("a", 1.0), entry("b", 2.0)))); sam.sync()
        suspend fun mine() = sam.store.all<SalaryConfig>(RecordTypes.PAYCHECK_SETTINGS).single()
        sam.sent.clear()
        sam.store.save(RecordTypes.PAYCHECK_SETTINGS, mine().let { it.copy(paycheckLog = it.paycheckLog.filter { e -> e.id == "b" }.map { e -> e.copy(netPay = 3.0) } + entry("c", 4.0)) }); both()
        assertEquals(listOf("DELETE", "PATCH", "POST"), sam.sent.map { it.substringBefore(" ") }.sorted())
        assertEquals(listOf("b" to 3.0, "c" to 4.0), alex.store.all<SalaryConfig>(RecordTypes.PAYCHECK_SETTINGS).single().paycheckLog.map { it.id to it.netPay })
    }

    @Test fun `a year closed or reopened offline goes in the right order with its paychecks`() = runBlocking<Unit> {
        fun entry(i: String) = PaycheckLogEntry(i, day("2026-11-27"), 3200.0, 2000.0)
        suspend fun Phone.pay() = store.all<SalaryConfig>(RecordTypes.PAYCHECK_SETTINGS).single()
        suspend fun edit(change: (SalaryConfig) -> SalaryConfig) = sam.store.save(RecordTypes.PAYCHECK_SETTINGS, change(sam.pay()))
        sam.store.save(RecordTypes.PAYCHECK_SETTINGS, SalaryConfig(hourlyRate = 40.0, paycheckLog = listOf(entry("a"), entry("b")))); sam.sync()

        edit { it.copy(paycheckLog = it.paycheckLog.filter { e -> e.id == "b" } + entry("c")) }
        edit { it.closeYear(2026) }
        both()
        assertTrue(sam.waiting.isEmpty())
        assertEquals(listOf("b", "c"), alex.pay().paycheckLog.map { it.id }.sorted()); assertTrue(alex.pay().isClosed(2026))

        edit { it.reopenYear(2026) }
        edit { it.copy(paycheckLog = it.paycheckLog.filter { e -> e.id == "b" } + entry("d")) }
        both()
        assertTrue(sam.waiting.isEmpty())
        assertEquals(listOf("b", "d"), alex.pay().paycheckLog.map { it.id }.sorted()); assertFalse(alex.pay().isClosed(2026))
    }

    @Test fun `tax figures saved on the server are worked out from, offline too`() = runBlocking<Unit> {
        try {
            sam.sync()
            assertEquals(192_300.0, FederalTaxTables.socialSecurityWageBase(2028), 0.0)
            val put = """{"figures": {"social_security_wage_base": 200000, "state_rates": {"PA": 3.5}, "standard_deduction": {"SINGLE": 17000, "MARRIED_FILING_JOINTLY": 34000, "MARRIED_FILING_SEPARATELY": 17000, "HEAD_OF_HOUSEHOLD": 25500},
                "brackets": {"rates": [10, 20], "up_to": {"SINGLE": [1000], "MARRIED_FILING_JOINTLY": [2000], "MARRIED_FILING_SEPARATELY": [1000], "HEAD_OF_HOUSEHOLD": [1500]}}}, "expected_version": 0}"""
            sam.http.send("PUT", "/households/home/tax-figures/2028", Json.parseToJsonElement(put) as kotlinx.serialization.json.JsonObject)
            sam.sync()
            FederalTaxTables.setSaved(emptyMap())
            sam.restarted().store.open()
            assertEquals(2028, FederalTaxTables.tableYear(2029)); assertEquals(2027, FederalTaxTables.tableYear(2027))
            assertEquals(200_000.0, FederalTaxTables.socialSecurityWageBase(2028), 0.0)
            assertEquals(17_000.0, FederalTaxTables.standardDeduction(FilingStatus.SINGLE, 2028), 0.0)
            assertEquals(100.0 + 200.0, FederalTaxTables.calculateTax(2_000.0, FilingStatus.SINGLE, 2028), 1e-6)
            assertEquals(0.035, FederalTaxTables.estimateStateTaxRate("pa", 2028), 1e-9); assertEquals(0.0307, FederalTaxTables.estimateStateTaxRate("PA", 2027), 1e-9)
            sam.store.clear()
            assertEquals(2027, FederalTaxTables.tableYear(2028))
        } finally { FederalTaxTables.setSaved(emptyMap()) }
    }

    @Test fun `a receipt attached offline is sent with its bill`() = runBlocking<Unit> {
        shared()
        val sha = sam.attachments.write("%PDF-1.4 a receipt".toByteArray())
        sam.store.save(RecordTypes.BILL, sam.bill().let { it.copy(statementEntries = listOf(StatementEntry(sha, day("2026-12-01"), "December"))) }); both()
        assertEquals(StatementEntry(sha, day("2026-12-01"), "December"), alex.bill().statementEntries.single())
        assertEquals("%PDF-1.4 a receipt", alex.http.download(alex.store.filePath(sha)!!).decodeToString()); assertEquals(0, sam.waiting.size)
    }

    @Test fun `private and joint records, and records taken away`() = runBlocking<Unit> {
        shared()
        val key = Key(RecordTypes.BILL, alex.bill().id)
        assertEquals(sam.store.ledger.value.me, alex.store.ledger.value.person(key))
        alex.store.save(RecordTypes.BILL, alex.bill().copy(personUserId = alex.store.ledger.value.me)); both()
        assertEquals(alex.store.ledger.value.me, sam.store.ledger.value.person(Key(RecordTypes.BILL, sam.bill().id)))
        sam.store.save(RecordTypes.BANK_ACCOUNT, BankAccount("acct", "Joint", "CHECKING", 5.0)); sam.sync()
        sam.store.set(RecordTypes.BANK_ACCOUNT, "acct", "joint", JsonPrimitive(true)); both()
        assertNull(alex.store.ledger.value.person(alex.store.ledger.value.rowsOf(RecordTypes.BANK_ACCOUNT).single().key))
        sam.store.save(RecordTypes.GOAL, FinancialGoal("g", "Surprise")); both()
        assertEquals(1, alex.store.all<FinancialGoal>(RecordTypes.GOAL).size)
        sam.http.send("POST", "/households/home/share", Json.parseToJsonElement("""{"types":["goal"],"visibility":"private"}"""))
        both()
        assertEquals(1 to 0, sam.store.all<FinancialGoal>(RecordTypes.GOAL).size to alex.store.all<FinancialGoal>(RecordTypes.GOAL).size)
    }

    @Test fun `a server restored from a backup starts this phone over, keeping what it hadn't sent`() = runBlocking<Unit> {
        shared()
        sam.store.save(RecordTypes.BILL, sam.bill().copy(notes = "unsent"))
        var once = true
        sam.before = { _, p -> if ("/changes" in p && once) { once = false; throw ApiError(410, "resync") } }
        both()
        assertEquals("unsent" to 1, alex.bill().notes to sam.bills().size)
    }

    @Test fun `someone else signing in finds nothing of the last person's`() = runBlocking<Unit> {
        shared()
        sam.store.enter("someone-else", "home"); assertEquals(0, sam.bills().size); assertNull(sam.store.ledger.value.cursor)
    }

    @Test fun `the imported household reads the same as before`() = runBlocking<Unit> {
        TestServer(golden = true).use { s ->
            val p = Phone(s.signIn()).enter(); p.sync()
            assertTrue(p.bills().isNotEmpty())
            // Saving every record unchanged must not count as an edit.
            val l = p.store.ledger.value
            for (t in SERIALIZERS.keys) {
                assertEquals("$t can all be read", l.rowsOf(t).size, p.store.all<Any>(t).size)
                for (r in p.store.all<Any>(t)) p.store.save(t, r)
            }
            assertEquals(emptyMap<Key, Edit>(), p.waiting)
        }
    }
}
