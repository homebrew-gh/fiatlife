package com.fiatlife.app.data.server

import android.content.Context
import android.util.Log
import com.fiatlife.app.domain.model.BillName
import com.fiatlife.app.domain.model.LinkRole
import com.fiatlife.app.domain.model.LinkTarget
import com.fiatlife.app.domain.model.LinkTargets
import com.fiatlife.app.domain.model.SpendingMonth
import com.fiatlife.app.domain.model.Txn
import com.fiatlife.app.domain.model.TxnLink
import com.fiatlife.app.domain.model.TxnPart
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.intOrNull
import java.io.File
import java.math.BigDecimal
import java.math.RoundingMode
import java.time.YearMonth

private const val TAG = "BankFeed"

/** The phone's copy of recent bank transactions: this month's and last month's, and six months of sums. */
@Serializable
data class BankCopy(
    val me: String,
    val household: String,
    val transactions: List<Txn> = emptyList(),
    /** This month last. */
    val months: List<SpendingMonth> = emptyList(),
    val at: Long = 0L,
    /** Whether this person has connected CypherLog, which is done in the web app. */
    val cypherLog: Boolean = false
) {
    /** Whether any transaction has come in: without one, the budget is kept by hand. */
    val hasAny: Boolean get() = transactions.isNotEmpty() || months.any { it.categories.isNotEmpty() || it.income > 0 || it.unsorted > 0 }

    /** [month]'s sums by category. */
    fun spent(month: String): Map<String, Double> = months.firstOrNull { it.month == month }?.categories.orEmpty()
}

/** What to open on Spending: everything that needs a look, or one transaction of it. */
data class Wanted(val transaction: String? = null)

/** Where the copy is kept. */
interface BankShelf {
    fun read(): String?
    fun write(value: String)
    fun clear()
}

class BankFile(context: Context) : BankShelf {
    private val file = File(context.noBackupFilesDir, "bank.json")
    override fun read(): String? = file.takeIf { it.exists() }?.readText()
    override fun write(value: String) {
        val part = File(file.path + ".part")
        part.writeText(value)
        part.renameTo(file)
    }
    override fun clear() { file.delete() }
}

/**
 * Bank transactions. They aren't records: the change feed never holds them, and sorting one happens on
 * the server, so it needs a connection. What was last fetched can be read without one.
 */
class BankFeed(private val session: ServerSession, private val shelf: BankShelf, private val now: () -> Long = System::currentTimeMillis) {
    private val json = Json { ignoreUnknownKeys = true }
    private val lock = Mutex()
    private var opened = false
    private val state = MutableStateFlow<BankCopy?>(null)

    /** The signed-in person's copy, or null before there is one. */
    val copy: Flow<BankCopy?> = combine(state, session.account) { c, a -> c?.takeIf { it.me == a.userId && it.household == a.household?.slug } }.distinctUntilChanged()

    /** Set when another screen sends the person to what needs a look; Spending takes it back. */
    val wanted = MutableStateFlow<Wanted?>(null)

    /** Read the phone's copy, so there is something to show before the server answers. */
    suspend fun open() = lock.withLock { load() }

    private fun load() {
        if (opened) return
        opened = true
        state.value = runCatching { shelf.read()?.let { json.decodeFromString(BankCopy.serializer(), it) } }.getOrNull()
    }

    /** Fetch what's new, unless that was done minutes ago. Throws what [ServerHttp] throws. */
    suspend fun refresh(force: Boolean = true) = lock.withLock {
        load()
        val account = session.account.value
        val home = account.household?.slug ?: return@withLock
        val had = state.value?.takeIf { it.me == account.userId && it.household == home }
        if (!force && had != null && now() - had.at in 0 until EVERY_MS) return@withLock
        val month = YearMonth.now()
        val got = try {
            val sums = get("/spending?months=6").objects("months").map(::month)
            val connected = (http().send("GET", "/me/peer-tokens", null) as? JsonObject)?.objects("peer_tokens").orEmpty().any { it.str("app") == "cypherlog" }
            BankCopy(account.userId, home, list(month.minusMonths(1), month), sums, now(), connected)
        } catch (e: ApiError) {
            // A server older than 2.1 has no transactions. Any other trouble here is no reason to stop the sync.
            if (e.status == 401) throw e
            if (e.status != 404) Log.w(TAG, "transactions weren't fetched: ${e.message}")
            return@withLock
        }
        // Signed out, or someone else signed in, meanwhile.
        val after = session.account.value
        if (after.userId != got.me || !after.signedIn) return@withLock
        state.value = got
        shelf.write(json.encodeToString(BankCopy.serializer(), got))
    }

    /** The transactions of one month, straight from the server. */
    suspend fun month(month: YearMonth): List<Txn> = list(month, month)

    private suspend fun list(first: YearMonth, last: YearMonth): List<Txn> {
        val out = mutableListOf<Txn>()
        var cursor: String? = null
        do {
            val page = get("/transactions?from=${first.atDay(1)}&to=${last.atEndOfMonth()}&limit=500" + (cursor?.let { "&cursor=" + java.net.URLEncoder.encode(it, "UTF-8") } ?: ""))
            out += page.objects("transactions").map(::transaction)
            cursor = page.str("next_cursor")
        } while (cursor != null)
        return out
    }

    // ---- Sorting ----

    /**
     * Give a transaction a category. [always] makes a rule for its merchant too: rules leave alone what
     * a person chose, so then the transaction itself is set as well.
     */
    suspend fun categorize(t: Txn, category: String, always: Boolean = false) = change {
        if (always) send("POST", "/transaction-rules", "merchant" to JsonPrimitive(t.merchant), "category" to JsonPrimitive(category))
        if (!always || t.source == "person") {
            val item = buildJsonObject { put("id", JsonPrimitive(t.id)); put("category", JsonPrimitive(category)) }
            send("POST", "/transactions/categorize", "items" to JsonArray(listOf(item)))
        }
    }

    /** Divide a transaction between categories. No parts puts it back together. */
    suspend fun split(id: String, parts: List<TxnPart>) = change {
        send("POST", "/transactions/$id/split", "splits" to JsonArray(parts.map { p ->
            buildJsonObject { put("category", JsonPrimitive(p.category)); put("amount", JsonPrimitive(BigDecimal.valueOf(p.amount).setScale(2, RoundingMode.HALF_UP).toPlainString())) }
        }))
    }

    /** The bill it paid, which marks the bill paid, and later ones like it; null says it paid none, and takes that back. */
    suspend fun setBill(id: String, bill: String?) = change { send("POST", "/transactions/$id/bill", "bill_id" to (bill?.let(::JsonPrimitive) ?: JsonNull)) }

    /** What it came to is the bill's price now, or (false) the price stays as it was. */
    suspend fun setPrice(id: String, update: Boolean) = change { send("POST", "/transactions/$id/price", "update" to JsonPrimitive(update)) }

    // ---- CypherLog ----

    /** CypherLog's businesses or projects with [text] in their name. */
    suspend fun targets(role: LinkRole, text: String): LinkTargets {
        val a = http().send("GET", "/linked-targets?type=${role.kind}&q=" + java.net.URLEncoder.encode(text.trim(), "UTF-8"), null) as? JsonObject ?: throw ApiError(0, "not_fiatlife")
        return LinkTargets(a.str("status").orEmpty(), a.objects("targets").map {
            LinkTarget(it.str("ref").orEmpty(), it.str("name").orEmpty(), it.str("detail")?.replace('_', ' '), it.str("visibility") == "household")
        })
    }

    /**
     * Link a payment to a business or project; null takes the link off and keeps it off. [always] links
     * every payment to its merchant, past and future.
     */
    suspend fun link(t: Txn, role: LinkRole, ref: String?, always: Boolean = false) = change {
        if (always) send("POST", "/link-rules", "merchant" to JsonPrimitive(t.merchant), "ref" to JsonPrimitive(ref), "transaction_id" to JsonPrimitive(t.id))
        else send("PUT", "/transactions/${t.id}/links/${role.key}", "ref" to JsonPrimitive(ref))
    }

    private suspend fun change(work: suspend () -> Unit) {
        work()
        // It is saved by now: a lost connection only means the list is updated later.
        try { refresh() } catch (e: Unreachable) { Log.w(TAG, "saved, but the list wasn't fetched again") }
    }

    private fun home() = "/households/${session.account.value.household?.slug ?: throw ApiError(404, "no_household")}"
    private fun http() = session.http() ?: throw Unreachable(Unreachable.Reason.OFFLINE)
    private suspend fun get(path: String) = http().send("GET", home() + path, null) as? JsonObject ?: throw ApiError(0, "not_fiatlife")
    private suspend fun send(method: String, path: String, vararg body: Pair<String, JsonElement>) { http().send(method, home() + path, JsonObject(body.toMap())) }

    private companion object { const val EVERY_MS = 5 * 60_000L }
}

private fun JsonObject.amount(key: String) = str(key)?.toDoubleOrNull() ?: 0.0

private fun transaction(t: JsonObject): Txn {
    val bill = t["suggested_bill"] as? JsonObject
    fun link(role: LinkRole) = ((t["links"] as? JsonObject)?.get(role.key) as? JsonObject)?.let { TxnLink(it.str("ref").orEmpty(), it.str("name"), it.str("url"), it.str("source") == "rule") }
    return Txn(
        id = t.str("id")!!,
        accountId = t.str("account_id").orEmpty(),
        accountName = t.str("account_name").orEmpty(),
        date = t.str("date").orEmpty(),
        pending = t.isTrue("pending"),
        amount = t.amount("amount"),
        name = t.str("payee").orEmpty().ifBlank { t.str("description").orEmpty() }.ifBlank { "No description" },
        description = t.str("description").orEmpty(),
        merchant = t.str("merchant").orEmpty(),
        category = t.str("category"),
        source = t.str("source"),
        splits = (t["splits"] as? JsonArray)?.filterIsInstance<JsonObject>()?.map { TxnPart(it.str("category").orEmpty(), it.amount("amount")) },
        billId = t.str("bill_id"),
        suggestedBillId = bill?.str("id"),
        suggestedBillName = bill?.str("name"),
        suggestedBillAmount = bill?.str("amount")?.toDoubleOrNull(),
        otherBills = bill?.takeIf { it["others"] is JsonArray }?.objects("others").orEmpty().map { BillName(it.str("id").orEmpty(), it.str("name").orEmpty()) },
        billAuto = t.isTrue("bill_auto"),
        marksNext = t.isTrue("bill_marks_next"),
        oldPrice = t.str("old_price")?.toDoubleOrNull(),
        accountShared = t.str("account_visibility") == "household",
        business = link(LinkRole.BUSINESS),
        project = link(LinkRole.PROJECT)
    )
}

private fun month(m: JsonObject) = SpendingMonth(
    month = m.str("month").orEmpty(),
    income = m.amount("income"),
    unsorted = (m["unsorted"] as? JsonPrimitive)?.intOrNull ?: 0,
    categories = (m["categories"] as? JsonObject).orEmpty().mapValues { (it.value as? JsonPrimitive)?.content?.toDoubleOrNull() ?: 0.0 }
)
