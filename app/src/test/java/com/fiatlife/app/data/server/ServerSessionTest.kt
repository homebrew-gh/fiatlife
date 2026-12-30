package com.fiatlife.app.data.server

import com.fiatlife.app.data.notification.ReminderPicker
import com.fiatlife.app.domain.model.*
import com.fiatlife.app.ui.viewmodel.Difference
import com.fiatlife.app.ui.viewmodel.describe
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonPrimitive
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import java.net.ServerSocket
import kotlin.concurrent.thread

/** Signing in, staying signed in, and sending by itself, against a real server. */
class ServerSessionTest {
    private lateinit var server: TestServer
    private lateinit var owner: ServerHttp
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    @Before fun start() { server = TestServer(); owner = server.signIn(); server.join(owner, "alex") }
    @After fun stop() { scope.cancel(); server.close() }

    private class Saved(var text: String? = null) : AccountShelf {
        override fun read() = text
        override fun write(value: String): Boolean { text = value; return true }
    }

    /** The app on one phone, from its saved sign-in to its background sending. */
    private inner class App(val saved: Saved = Saved(), val shelf: MemoryShelf = MemoryShelf()) {
        var filesForgotten = 0
        var later = 0
        val store = RecordStore(shelf, MemoryAttachments())
        val session = ServerSession(saved, store, allowHttp = true) { filesForgotten++ }
        val syncer = Syncer(session, store, scope) { later++ }
        val view = HouseholdView(session, store)
        suspend fun signedIn(who: String) = apply { session.useAddress(server.url); session.signInWithPassword(who, TEST_PASSWORD); assertTrue(syncer.run()) }
        suspend fun sent() = withTimeout(10_000) { store.ledger.first { it.edits.isEmpty() } }
    }

    private fun problem(work: suspend () -> Unit): String = assertThrows(SignInProblem::class.java) { runBlocking { work() } }.message!!

    @Test fun `only a FiatLife server is taken as one`() = runBlocking<Unit> {
        val app = App()
        assertTrue(problem { app.session.useAddress("not an address") }.contains("isn't an address"))
        ServerSocket(0).use { other ->
            thread(isDaemon = true) {
                runCatching {
                    other.accept().use { c ->
                        c.getInputStream().bufferedReader().run { while (!readLine().isNullOrEmpty()) Unit }
                        c.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nrouter".toByteArray())
                    }
                }
            }
            assertTrue(problem { app.session.useAddress("http://127.0.0.1:${other.localPort}") }.contains("isn't FiatLife"))
        }
        assertEquals("", app.session.account.value.address)
        app.session.useAddress("${server.url}/")
        assertEquals(server.url, app.session.account.value.address)
        // Outside tests an address without encryption is refused.
        assertTrue(problem { ServerSession(Saved(), app.store).useAddress(server.url) }.contains("isn't an address"))
    }

    @Test fun `a password sign-in lasts until signing out, which leaves nothing behind`() = runBlocking<Unit> {
        val app = App()
        app.session.useAddress(server.url)
        assertEquals("That username or password is not right.", problem { app.session.signInWithPassword("sam", "wrong password here") })
        assertFalse(app.session.account.value.signedIn)
        app.session.signInWithPassword(" Sam ", TEST_PASSWORD)
        assertEquals("home", app.session.account.value.household?.slug)
        assertEquals(setOf("sam", "alex"), app.session.account.value.members.map { it.username }.toSet())
        app.store.save(RecordTypes.GOAL, FinancialGoal("g", "Trip")); assertTrue(app.syncer.run())
        // Opened again without the server.
        val again = App(app.saved, MemoryShelf(app.shelf.kept))
        assertTrue(again.session.account.value.signedIn)
        assertEquals("Trip", again.store.all<FinancialGoal>(RecordTypes.GOAL).single().name)
        val token = again.session.account.value.token
        again.session.signOut()
        assertEquals(Account(address = server.url), again.session.account.value)
        assertEquals(Ledger(), again.shelf.kept); assertEquals(1, again.filesForgotten)
        val old = ServerHttp(owner.address, { token })
        assertEquals(401, assertThrows(ApiError::class.java) { runBlocking { old.send("GET", "/me/profile", null) } }.status)
    }

    @Test fun `a change is sent by itself, and waits when the server is gone`() = runBlocking<Unit> {
        val app = App().signedIn("sam")
        app.syncer.start()
        app.store.save(RecordTypes.GOAL, FinancialGoal("g", "Trip"))
        app.sent()
        val alex = App().signedIn("alex")
        assertEquals("Trip", alex.store.all<FinancialGoal>(RecordTypes.GOAL).single().name)
        server.close()
        app.store.save(RecordTypes.GOAL, app.store.get<FinancialGoal>(RecordTypes.GOAL, "g")!!.copy(name = "Long trip"))
        withTimeout(10_000) { app.syncer.state.first { it.problem != null } }
        assertTrue(app.syncer.state.value.problem!!.startsWith("Your server didn't answer"))
        assertEquals(1, app.store.ledger.value.edits.size); assertTrue(app.later > 0)
        assertTrue("still signed in", app.session.account.value.signedIn)
    }

    @Test fun `when the server ends a sign-in, unsent changes wait for the same person`() = runBlocking<Unit> {
        val app = App().signedIn("sam")
        ServerHttp(owner.address, { app.session.account.value.token }).send("POST", "/auth/logout", null)
        app.store.save(RecordTypes.GOAL, FinancialGoal("g", "Trip"))
        app.syncer.run()
        assertFalse(app.session.account.value.signedIn)
        assertEquals(1, app.store.ledger.value.edits.size)
        app.signedIn("sam"); assertEquals(0, app.store.ledger.value.edits.size)
        assertEquals("Trip", App().signedIn("alex").store.all<FinancialGoal>(RecordTypes.GOAL).single().name)
        // Somebody else on this phone starts with their own records only.
        app.session.shareAll(listOf(RecordTypes.GOAL), false)
        app.session.expired(); app.store.save(RecordTypes.GOAL, FinancialGoal("h", "Not alex's"))
        // They are asked before someone's unsent changes are dropped, and aren't signed in until they answer.
        fun ask() = assertThrows(OtherPersonsChanges::class.java) { runBlocking { app.session.signInWithPassword("alex", TEST_PASSWORD) } }
        val asked = ask()
        assertEquals(1, asked.count); assertFalse(app.session.account.value.signedIn)
        app.session.decline(asked)
        assertEquals(401, assertThrows(ApiError::class.java) { runBlocking { app.session.signInAnyway(asked) } }.status)
        assertEquals(setOf("Trip", "Not alex's"), app.store.all<FinancialGoal>(RecordTypes.GOAL).map { it.name }.toSet())
        app.session.signInAnyway(ask()); assertTrue(app.syncer.run())
        assertEquals("alex", app.session.account.value.username)
        assertEquals(0, app.store.all<FinancialGoal>(RecordTypes.GOAL).size)
    }

    @Test fun `another address asks for the password again and loses nothing`() = runBlocking<Unit> {
        val app = App().signedIn("sam"); app.store.save(RecordTypes.GOAL, FinancialGoal("g", "Trip"))
        val token = app.session.account.value.token
        app.session.useAddress(server.url)
        assertEquals("the same address changes nothing", token, app.session.account.value.token)
        // The same server by another name, as .local and StartTunnel are.
        val other = server.url.replace("127.0.0.1", "localhost")
        assertThrows(Unreachable::class.java) { runBlocking { app.session.useAddress("http://127.0.0.1:1") } }
        assertTrue("still signed in while the new one doesn't answer", app.session.account.value.signedIn)
        val old = app.session.leaving()!!; val before = app.session.http()!!
        app.session.useAddress(other)
        app.session.account.value.let { assertEquals(other, it.address); assertNull(it.token); assertEquals("", it.trying) }
        assertFalse(app.saved.text!!.contains(token!!))
        // An answer that was on its way doesn't bring the sign-in back, or end the next one.
        app.session.refresh(); assertFalse(app.session.account.value.signedIn)
        app.session.signInWithPassword("sam", TEST_PASSWORD)
        app.session.expired(token); assertTrue(app.session.account.value.signedIn)
        old.send("POST", "/auth/logout", null)
        assertEquals("the new sign-in never goes to the old address", 401, assertThrows(ApiError::class.java) { runBlocking { before.send("GET", "/me/profile", null) } }.status)
        assertEquals(1, app.store.ledger.value.edits.size); assertTrue(app.syncer.run())
        assertEquals("Trip", App().signedIn("alex").store.all<FinancialGoal>(RecordTypes.GOAL).single().name)
    }

    @Test fun `an address that didn't answer yet is remembered, and nothing is signed in there`() = runBlocking<Unit> {
        val app = App()
        assertThrows(Unreachable::class.java) { runBlocking { app.session.useAddress("http://127.0.0.1:1/app") } }
        val again = App(app.saved)
        assertEquals("", again.session.account.value.address); assertEquals("http://127.0.0.1:1", again.session.account.value.trying)
        assertTrue(problem { again.session.useAddress("[Interface]\nPrivateKey = not-a-real-key") }.contains("WireGuard"))
        assertFalse(app.saved.text!!.contains("Interface"))
        again.session.useAddress(server.url)
        assertEquals("", again.session.account.value.trying)
    }

    @Test fun `mine, theirs and combined`() = runBlocking<Unit> {
        val sam = App().signedIn("sam"); val alex = App().signedIn("alex")
        val alexId = alex.session.account.value.userId
        sam.store.save(RecordTypes.BANK_ACCOUNT, BankAccount("a", "Sam's", "CHECKING", 1.0)); sam.store.save(RecordTypes.BANK_ACCOUNT, BankAccount("b", "Both", "CHECKING", 2.0))
        sam.store.set(RecordTypes.BANK_ACCOUNT, "b", "joint", JsonPrimitive(true))
        sam.store.save(RecordTypes.BILL, Bill(id = "c", name = "Sam's bill", amount = 5.0)); sam.store.save(RecordTypes.BILL, Bill(id = "d", name = "Alex's phone", amount = 5.0, personUserId = alexId))
        assertTrue(sam.syncer.run())
        alex.store.save(RecordTypes.BANK_ACCOUNT, BankAccount("x", "Alex's", "CHECKING", 3.0)); assertTrue(alex.syncer.run()); assertTrue(sam.syncer.run())
        suspend fun banks() = sam.view.shown(RecordTypes.BANK_ACCOUNT, sam.store.watch<BankAccount>(RecordTypes.BANK_ACCOUNT)) { it.id }.first().map { it.name }.toSet()
        suspend fun bills() = sam.view.shown(RecordTypes.BILL, sam.store.watch<Bill>(RecordTypes.BILL)) { it.id }.first().map { it.name }.toSet()
        assertEquals(listOf("sam", "alex"), sam.session.account.value.members.sortedByDescending { it.user_id == sam.view.me }.map { it.username })
        assertEquals(setOf("Sam's", "Both", "Alex's") to setOf("Sam's bill", "Alex's phone"), banks() to bills())
        sam.view.show(sam.view.me); assertEquals(setOf("Sam's") to setOf("Sam's bill"), banks() to bills())
        sam.view.show(alexId); assertEquals(setOf("Alex's") to setOf("Alex's phone"), banks() to bills())
        // Made private, all or none: a joint account can't be.
        val no = assertThrows(ApiError::class.java) { runBlocking { sam.session.shareAll(listOf(RecordTypes.BANK_ACCOUNT), false) } }
        assertTrue(no.code, "joint" in no.code)
        sam.store.set(RecordTypes.BANK_ACCOUNT, "b", "joint", JsonPrimitive(false)); assertTrue(sam.syncer.run())
        assertEquals(2, sam.session.shareAll(listOf(RecordTypes.BANK_ACCOUNT), false))
        assertTrue(alex.syncer.run()); assertEquals(listOf("Alex's"), alex.store.all<BankAccount>(RecordTypes.BANK_ACCOUNT).map { it.name })
    }

    @Test fun `a clash is put in words a person can choose from`() = runBlocking<Unit> {
        val sam = App().signedIn("sam"); val alex = App().signedIn("alex")
        sam.store.save(RecordTypes.BILL, Bill(id = "c", name = "Power", amount = 80.0)); assertTrue(sam.syncer.run()); assertTrue(alex.syncer.run())
        alex.store.save(RecordTypes.BILL, alex.store.all<Bill>(RecordTypes.BILL).single().copy(amount = 95.0)); assertTrue(alex.syncer.run())
        sam.store.save(RecordTypes.BILL, sam.store.all<Bill>(RecordTypes.BILL).single().copy(amount = 90.0)); assertTrue(sam.syncer.run())
        val (key, edit) = sam.store.ledger.value.edits.entries.single()
        val shown = describe(sam.store.ledger.value, key, edit)
        assertEquals("Bill: Power", shown.name)
        assertEquals(listOf(Difference("Amount", "90.00", "95.00")), shown.differences)
        assertEquals("Keep mine" to "Use theirs", shown.keep to shown.drop)
        sam.store.settle(key, mine = false)
        assertEquals(95.0, sam.store.ledger.map { it.records(RecordTypes.BILL).size }.first().let { sam.store.all<Bill>(RecordTypes.BILL).single().amount }, 0.0)
    }

    @Test fun `reminders check the server first, and still come without it`() = runBlocking<Unit> {
        val now = System.currentTimeMillis()
        val soon = java.util.Calendar.getInstance().apply { set(java.util.Calendar.HOUR_OF_DAY, 0); set(java.util.Calendar.MINUTE, 0); set(java.util.Calendar.SECOND, 0); set(java.util.Calendar.MILLISECOND, 0); add(java.util.Calendar.DAY_OF_YEAR, 3) }.timeInMillis
        fun once(id: String) = Bill(id = id, name = id, amount = 10.0, isRecurring = false, renewalDateMillis = soon, createdAt = now)
        val sam = App().signedIn("sam")
        sam.store.save(RecordTypes.BILL, once("Water")); sam.store.save(RecordTypes.BILL, once("Boiler")); assertTrue(sam.syncer.run())
        suspend fun reminded() = ReminderPicker(sam.syncer, sam.store).pick(setOf(3), now).map { it.bill!!.name to it.days }.toSet()
        assertEquals(setOf("Water" to 3, "Boiler" to 3), reminded())
        // Alex pays one from another phone, and Sam's app isn't opened.
        val alex = App().signedIn("alex")
        val water = alex.store.all<Bill>(RecordTypes.BILL).single { it.name == "Water" }
        alex.store.save(RecordTypes.BILL, water.copy(isPaid = true, lastPaidDate = now)); assertTrue(alex.syncer.run())
        assertEquals(setOf("Boiler" to 3), reminded())
        server.close()
        assertEquals(setOf("Boiler" to 3), reminded())
    }
}
