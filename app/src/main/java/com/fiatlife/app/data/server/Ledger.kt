package com.fiatlife.app.data.server

import com.fiatlife.app.domain.model.BankAccount
import com.fiatlife.app.domain.model.Bill
import com.fiatlife.app.domain.model.Biller
import com.fiatlife.app.domain.model.BitcoinWallet
import com.fiatlife.app.domain.model.BudgetConfig
import com.fiatlife.app.domain.model.CreditAccount
import com.fiatlife.app.domain.model.FinancialGoal
import com.fiatlife.app.domain.model.PhysicalCash
import com.fiatlife.app.domain.model.SalaryConfig
import com.fiatlife.app.domain.model.mergeBudget
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import java.time.Instant
import java.util.UUID

/**
 * What this phone knows: the server's rows as it last sent them, and the edits made here that it
 * hasn't taken yet. The two are never mixed. A screen sees a row with its edit on top; a clash still
 * has both sides to show. Everything in this file is a plain function from one [Ledger] to the next,
 * so there is no network, clock or disk to get in a test's way.
 */

@Serializable
data class Key(val type: String, val id: String)

/** Why an edit is waiting for a person instead of being sent. */
@Serializable
enum class Stuck {
    /** Someone else changed the same fields. */
    CLASH,
    /** Changed here, deleted there. */
    DELETED_THERE,
    /** Deleted here, changed there. */
    CHANGED_THERE,
    /** Paid here, and marked paid there before this arrived. */
    PAID_THERE,
    /** The server said no; [Edit.code] is its reason. */
    REFUSED
}

/**
 * Everything unsent about one row. [want] holds the changed columns and [base] what the server had in
 * them when they were changed; references hold this app's ids. [sent] is what was last put on the
 * wire: if the answer got lost, finding those values on the server is not somebody else's edit.
 */
@Serializable
data class Edit(
    val create: Boolean = false,
    val deleted: Boolean = false,
    val base: Map<String, JsonElement> = emptyMap(),
    val want: Map<String, JsonElement> = emptyMap(),
    val sent: Map<String, JsonElement>? = null,
    val at: Long = 0L,
    val stuck: Stuck? = null,
    val clashing: List<String> = emptyList(),
    val code: String = "",
    /** The row as it was, once the server has deleted it. */
    val last: JsonObject? = null
)

data class Child(val key: String, val type: String, val parent: String)

val CHILDREN: Map<String, List<Child>> = mapOf(
    RecordTypes.BILL to listOf(Child("paymentHistory", RecordTypes.BILL_PAYMENT, "bill_id")),
    RecordTypes.PAYCHECK_SETTINGS to listOf(
        Child("payRateHistory", RecordTypes.PAY_CHANGE, "paycheck_settings_id"),
        Child("paycheckLog", RecordTypes.PAYCHECK, "paycheck_settings_id")
    )
)
private val PARENT_COLUMN = CHILDREN.values.flatten().associate { it.type to it.parent }
private val PARENT_TYPE = CHILDREN.flatMap { (t, cs) -> cs.map { it.type to t } }.toMap()
private val ENTRIES = setOf(RecordTypes.PAY_CHANGE, RecordTypes.PAYCHECK)

/** The person's settings are one more row, with one column per setting. */
const val PREFERENCES = "preferences"
val PREFERENCES_KEY = Key(PREFERENCES, "me")

private val lenient = Json { ignoreUnknownKeys = true; coerceInputValues = true; encodeDefaults = true; explicitNulls = true }

val SERIALIZERS: Map<String, KSerializer<*>> = mapOf(
    RecordTypes.COMPANY to Biller.serializer(),
    RecordTypes.BILL to Bill.serializer(),
    RecordTypes.CREDIT_ACCOUNT to CreditAccount.serializer(),
    RecordTypes.BANK_ACCOUNT to BankAccount.serializer(),
    RecordTypes.BTC_WALLET to BitcoinWallet.serializer(),
    RecordTypes.CASH_HOLDING to PhysicalCash.serializer(),
    RecordTypes.GOAL to FinancialGoal.serializer(),
    RecordTypes.MONTHLY_BUDGET to BudgetConfig.serializer(),
    RecordTypes.PAYCHECK_SETTINGS to SalaryConfig.serializer()
)

@Suppress("UNCHECKED_CAST")
fun <T> decodeRecord(type: String, rec: JsonObject): T = lenient.decodeFromJsonElement(SERIALIZERS.getValue(type) as KSerializer<T>, rec)

@Suppress("UNCHECKED_CAST")
fun <T> encodeRecord(type: String, value: T): JsonObject = lenient.encodeToJsonElement(SERIALIZERS.getValue(type) as KSerializer<T>, value).jsonObject

data class Ledger(
    /** The signed-in person's id; [household] is the household's address on the server. */
    val me: String = "",
    val household: String = "",
    val rows: Map<Key, JsonObject> = emptyMap(),
    val edits: Map<Key, Edit> = emptyMap(),
    /** This app's id for a record it made, to the server's. */
    val ids: Map<String, String> = emptyMap(),
    val cursor: String? = null,
    /** The tax figures saved on the server, as it answered (`{"years": [...]}`). For reading only. */
    val taxFigures: JsonObject? = null
) : Ids {
    private val back: Map<String, String> by lazy { ids.entries.associate { (own, server) -> server to own } }

    override fun shown(serverId: String): String = back[serverId] ?: serverId

    /** The server makes version 7 ids. This app makes others, which mean nothing to it until sent. */
    override fun stored(id: String): String? = ids[id] ?: id.takeIf { V7.containsMatchIn(it) }

    // ---- What the screens see ----

    /** Rows with their edits on top, without deleted ones and what belongs to them. */
    val view: Map<Key, JsonObject> by lazy {
        val out = LinkedHashMap<Key, JsonObject>(rows)
        for ((key, e) in edits) {
            val row = rows[key]
            when {
                e.deleted -> out.remove(key)
                row != null -> out[key] = overlay(key, row, e)
                e.create -> out[key] = overlay(key, buildJsonObject {
                    put("id", JsonPrimitive(key.id))
                    put("owner_user_id", JsonPrimitive(me))
                    put("visibility", JsonPrimitive("household"))
                    put("created_utc", JsonPrimitive(iso(e.at)))
                }, e)
            }
        }
        val gone = out.entries.filter { (k, row) ->
            val parent = PARENT_COLUMN[k.type]?.let { row.str(it) } ?: return@filter false
            Key(PARENT_TYPE.getValue(k.type), shown(parent)) !in out
        }.map { it.key }
        gone.forEach(out::remove)
        out
    }

    private fun overlay(key: Key, row: JsonObject, e: Edit): JsonObject =
        JsonObject(row + e.want + if (e.want.isEmpty()) emptyMap() else mapOf("updated_utc" to JsonPrimitive(iso(e.at))))

    private val byType: Map<String, List<Map.Entry<Key, JsonObject>>> by lazy { view.entries.groupBy { it.key.type } }
    private val byParent: Map<String, List<Map.Entry<Key, JsonObject>>> by lazy {
        view.entries.filter { it.key.type in PARENT_COLUMN }.groupBy { shown(it.value.str(PARENT_COLUMN.getValue(it.key.type)).orEmpty()) }
    }

    fun rowsOf(type: String): List<Map.Entry<Key, JsonObject>> = byType[type].orEmpty()

    /** Records of a type with their files and lists, as the app keeps them. */
    fun records(type: String): List<JsonObject> = rowsOf(type).map { whole(it.key, it.value) }

    fun record(key: Key): JsonObject? = view[key]?.let { whole(key, it) }

    private fun childRows(c: Child, parentId: String): List<Map.Entry<Key, JsonObject>> {
        val by = when (c.type) { RecordTypes.BILL_PAYMENT -> "paid_date"; RecordTypes.PAYCHECK -> "pay_date"; else -> "effective_date" }
        return byParent[parentId].orEmpty().filter { it.key.type == c.type }.sortedWith(compareBy({ it.value.str(by) }, { it.key.id }))
    }

    private fun whole(key: Key, row: JsonObject): JsonObject {
        val rec = toApp(key.type, row, this).toMutableMap()
        rec["id"] = JsonPrimitive(key.id)
        rec += filesToApp(key.type, row)
        if (key.type == RecordTypes.MONTHLY_BUDGET) rec["categoryBudgets"] = categoriesToApp(row)
        for (c in CHILDREN[key.type].orEmpty()) {
            rec[c.key] = JsonArray(childRows(c, key.id).map { (k, r) ->
                val child = toApp(c.type, r, this) + filesToApp(c.type, r) + ("id" to JsonPrimitive(k.id))
                JsonObject(child - setOf("createdAt", "updatedAt") - if (c.type == RecordTypes.BILL_PAYMENT) setOf("id") else emptySet())
            })
        }
        return JsonObject(rec)
    }

    /** Whose a record is: a bill is its tagged person's, else its owner's. Null for a joint one (SCHEMA §1.6). */
    fun person(key: Key): String? {
        val row = view[key] ?: return null
        if (row.isTrue("joint")) return null
        return (if (key.type == RecordTypes.BILL) row.str("person_user_id") else null) ?: row.str("owner_user_id")
    }

    // ---- Saving ----

    /**
     * Take a record as a screen has it. [was] is the copy that screen started from: only what differs
     * between the two is an edit, so an old form can't undo what arrived while it was open.
     */
    fun save(type: String, rec: JsonObject, now: Long, was: JsonObject? = null): Ledger {
        val key = when (type) {
            RecordTypes.MONTHLY_BUDGET -> rowsOf(type).firstOrNull()?.key
            RecordTypes.PAYCHECK_SETTINGS -> rowsOf(type).firstOrNull { it.value.str("owner_user_id") == me }?.key
            else -> null
        } ?: Key(type, rec.str("id").orEmpty().ifEmpty { UUID.randomUUID().toString() })
        val mine = normal(type, rec)
        val seen = record(key)?.let { normal(type, it) }
        val before = (was ?: seen)?.let { normal(type, it) }
        if (seen == null) {
            val made = put(key, Edit(create = true, want = columns(type, mine).filterValues { it !is JsonNull }, at = now))
            return CHILDREN[type].orEmpty().fold(made) { l, c -> l.saveChildren(c, key.id, emptyList(), mine.objects(c.key), now) }
        }
        val from = columns(type, before!!)
        val edited = edit(key, from, columns(type, mine), columns(type, seen), now)
        return CHILDREN[type].orEmpty().fold(edited) { l, c -> l.saveChildren(c, key.id, before.objects(c.key), mine.objects(c.key), now) }
    }

    /** Set columns the app's records don't carry, such as `joint`. */
    fun set(key: Key, values: Map<String, JsonElement>, now: Long): Ledger {
        val row = view[key] ?: return this
        return edit(key, values.mapValues { (k, _) -> row[k] ?: JsonNull }, values, emptyMap(), now)
    }

    private fun edit(key: Key, from: Map<String, JsonElement>, to: Map<String, JsonElement>, shows: Map<String, JsonElement>, now: Long): Ledger {
        val changed = to.filter { (k, v) -> !same(key.type, k, from[k], v) }
        if (changed.isEmpty()) return this
        val old = edits[key] ?: Edit()
        val row = rows[key]
        val base = old.base.toMutableMap()
        // The budget is merged as a whole, so both of its columns go along.
        val fields = if (key.type == RecordTypes.MONTHLY_BUDGET) to else changed
        for (k in fields.keys) if (k !in base && !old.create) {
            // A value the screen filled in for an empty column isn't a difference from the server.
            base[k] = if (shows.isEmpty() || same(key.type, k, from[k], shows[k])) row?.get(k) ?: JsonNull else from[k] ?: JsonNull
        }
        val next = old.copy(base = base, want = old.want + fields, at = now)
        return put(key, if (row == null || old.create) next else rebase(key, next, row, fresh = false))
    }

    private fun saveChildren(c: Child, parent: String, before: List<JsonObject>, after: List<JsonObject>, now: Long): Ledger {
        var out = this
        fun cols(e: JsonObject) = columns(c.type, e)
        fun make(id: String, e: JsonObject) {
            val want = cols(e).filterValues { it !is JsonNull } + (c.parent to JsonPrimitive(parent))
            // What the bill looked like when it was marked paid here, to notice that someone else did it first.
            val bill = if (c.type == RecordTypes.BILL_PAYMENT) rows[Key(RecordTypes.BILL, parent)] else null
            val base = if (bill != null) mapOf(PAID_SO_FAR to (bill["last_paid_date"] ?: JsonNull)) else emptyMap()
            out = out.put(Key(c.type, id), Edit(create = true, base = base, want = want, at = now))
        }
        if (c.type == RecordTypes.BILL_PAYMENT) {
            // Payments have no ids in the app: match them by day and amount.
            val gone = before.map(::cols).toMutableList()
            val added = after.filter { p -> gone.indexOfFirst { alike(c.type, it, cols(p)) }.let { i -> if (i >= 0) gone.removeAt(i); i < 0 } }
            for (g in gone) {
                val hit = out.childRows(c, parent).firstOrNull { (_, r) -> alike(c.type, mapOf("paid_date" to (r["paid_date"] ?: JsonNull), "amount" to (r["amount"] ?: JsonNull)), g) }
                if (hit != null) out = out.delete(hit.key, now)
            }
            for (a in added) make(UUID.randomUUID().toString(), a)
            return out
        }
        val old = before.associateBy { it.str("id").orEmpty() }
        val kept = after.map { it.str("id").orEmpty() }.toSet()
        for (id in old.keys - kept) out = out.delete(Key(c.type, id), now)
        for (e in after) {
            val id = e.str("id").orEmpty()
            val key = Key(c.type, id)
            when {
                id.isEmpty() -> make(UUID.randomUUID().toString(), e)
                key in out.view -> out = out.edit(key, cols(old[id] ?: e), cols(e), emptyMap(), now)
                id !in old -> make(id, e)
                // Deleted elsewhere since this screen opened, and not touched on it: leave it deleted.
                !alike(c.type, cols(old.getValue(id)), cols(e)) -> make(UUID.randomUUID().toString(), e)
            }
        }
        return out
    }

    fun delete(key: Key, now: Long): Ledger {
        val e = edits[key]
        val children = CHILDREN[key.type].orEmpty().flatMap { c -> childRows(c, key.id).map { it.key } }
        // The server deletes them with it.
        val out = copy(edits = edits - children.toSet())
        if (key !in rows) {
            // Never left this phone, unless its answer got lost: then it has to be found to be deleted.
            return if (e?.sent == null) out.copy(edits = out.edits - key) else out.put(key, e.copy(deleted = true, at = now))
        }
        return out.put(key, Edit(deleted = true, at = now, base = rows.getValue(key).filterKeys { it in columnNames(key.type) }))
    }

    fun saveSettings(values: Map<String, JsonElement>, now: Long): Ledger {
        val have = settings
        val want = values.filter { (k, v) -> !Values.same(have[k], v) }
        if (want.isEmpty()) return this
        val old = edits[PREFERENCES_KEY] ?: Edit()
        return put(PREFERENCES_KEY, old.copy(want = old.want + want, at = now))
    }

    val settings: JsonObject by lazy {
        val row = rows[PREFERENCES_KEY]?.get("preferences") as? JsonObject ?: JsonObject(emptyMap())
        JsonObject(row + edits[PREFERENCES_KEY]?.want.orEmpty())
    }

    // ---- What the server says ----

    /** A row as the server now has it. */
    fun arrived(row: JsonObject): Ledger {
        val type = row.str("type") ?: return this
        if (type !in RecordTypes.PLURALS) return this
        val named = named(type, row)
        val key = Key(type, named.shown(row.str("id")!!))
        val had = named.rows[key]
        if (had != null && had.version > row.version) return named
        val out = named.copy(rows = named.rows + (key to row))
        val e = named.edits[key] ?: return out
        if (e.deleted) {
            val touched = !e.create && columnNames(type).any { !same(type, it, e.base[it], row[it]) } && row.str("updated_by").orEmpty().startsWith("user:")
            return out.put(key, e.copy(create = false, stuck = if (touched) Stuck.CHANGED_THERE else null, base = if (touched) e.base else row.filterKeys { it in columnNames(type) }))
        }
        return out.rebased(key, e.copy(create = false, stuck = e.stuck.takeIf { it == Stuck.REFUSED }), row)
    }

    /** The server's answer to a write of [cols]: what it holds now, however it chose to spell it. */
    fun answered(key: Key, cols: Map<String, JsonElement>, row: JsonObject): Ledger {
        val named = if (ids[key.id] == row.str("id") || key.id == row.str("id")) this else copy(ids = ids + (key.id to row.str("id")!!))
        val out = named.copy(rows = named.rows + (key to row))
        val e = out.edits[key] ?: return out
        val left = e.want.filter { (k, v) -> k !in cols || !out.same(key.type, k, v, cols[k]) }
        val base = left.mapValues { (k, _) -> row[k] ?: JsonNull }
        val next = e.copy(create = false, want = left, base = if (e.deleted) row.filterKeys { it in columnNames(key.type) } else base, sent = null)
        return if (left.isEmpty() && !e.deleted) out.copy(edits = out.edits - key) else out.put(key, next)
    }

    private fun rebased(key: Key, e: Edit, row: JsonObject): Ledger {
        val next = rebase(key, e, row, fresh = true)
        return if (next.want.isEmpty()) copy(edits = edits - key) else put(key, next)
    }

    /** Lay an edit on the row the server has now. Fields someone else has changed since stop it. */
    private fun rebase(key: Key, e: Edit, row: JsonObject, fresh: Boolean): Edit {
        if (key.type == RecordTypes.MONTHLY_BUDGET) return if (fresh) rebaseBudget(e, row) else e
        val want = if (fresh) e.want.filter { (k, v) -> !same(key.type, k, v, row[k]) } else e.want
        val clash = mutableListOf<String>()
        val base = want.mapValues { (k, v) ->
            val has = row[k] ?: JsonNull
            val ours = same(key.type, k, has, e.base[k]) || (e.sent != null && k in e.sent && same(key.type, k, has, e.sent[k])) || same(key.type, k, has, v)
            if (ours) has else (e.base[k] ?: JsonNull).also { clash += k }
        }
        val refused = e.stuck == Stuck.REFUSED
        return e.copy(want = want, base = base, clashing = clash, stuck = if (clash.isNotEmpty()) Stuck.CLASH else if (refused) Stuck.REFUSED else null)
    }

    /** Nobody has to choose for the budget: the edits made here go onto it as it is now. */
    private fun rebaseBudget(e: Edit, row: JsonObject): Edit {
        val server = budgetColumns(row)
        val from = if (e.sent != null && alike(RecordTypes.MONTHLY_BUDGET, server, e.sent)) e.sent else e.base
        val next = budgetColumns(mergeBudget(budgetOf(server), budgetOf(from), budgetOf(e.want)))
        if (alike(RecordTypes.MONTHLY_BUDGET, next, server)) return e.copy(want = emptyMap())
        return e.copy(base = server, want = next, sent = null)
    }

    private fun budgetOf(cols: Map<String, JsonElement>): BudgetConfig =
        decodeRecord(RecordTypes.MONTHLY_BUDGET, JsonObject(mapOf("periodMonth" to (cols["period_month"] ?: JsonPrimitive("")), "categoryBudgets" to categoriesToApp(JsonObject(cols)))))

    private fun budgetColumns(b: BudgetConfig) = columns(RecordTypes.MONTHLY_BUDGET, encodeRecord(RecordTypes.MONTHLY_BUDGET, b))
    private fun budgetColumns(row: JsonObject) = budgetColumns(budgetOf(row))

    /** The server deleted it, or this person can't see it any more. */
    fun gone(type: String, serverId: String): Ledger {
        val key = Key(type, shown(serverId))
        val row = rows[key] ?: return this
        val out = copy(rows = rows - key)
        val e = edits[key] ?: return out
        if (e.deleted) return out.copy(edits = edits - key)
        return out.put(key, e.copy(stuck = Stuck.DELETED_THERE, last = row, clashing = emptyList(), sent = null))
    }

    /** Everything the server has, in place of what was here. */
    fun replaced(all: List<JsonObject>): Ledger {
        val keep = all.mapNotNull { it.str("id") }.toSet()
        val lost = rows.filter { (k, r) -> k.type != PREFERENCES && r.str("id") !in keep }
        return all.fold(lost.entries.fold(this) { l, (k, r) -> l.gone(k.type, r.str("id")!!) }) { l, r -> l.arrived(r) }
    }

    fun settingsArrived(answer: JsonObject): Ledger {
        val out = copy(rows = rows + (PREFERENCES_KEY to answer))
        val e = edits[PREFERENCES_KEY] ?: return out
        val left = e.want.filter { (k, v) -> !Values.same((answer["preferences"] as? JsonObject)?.get(k), v) }
        return if (left.isEmpty()) out.copy(edits = edits - PREFERENCES_KEY) else out.put(PREFERENCES_KEY, e.copy(want = left))
    }

    /** Give a row the id this app already uses for it. */
    private fun named(type: String, row: JsonObject): Ledger {
        val id = row.str("id")!!
        if (id in back) return this
        val outside = row.str("external_id").orEmpty()
        val made = outside.removePrefix("client:").takeIf { outside.startsWith("client:") && edits[Key(type, it)]?.create == true }
            // Made here and on another device before either knew: there is only one of these.
            ?: edits.entries.firstOrNull { (k, e) ->
                k.type == type && e.create && (type == RecordTypes.MONTHLY_BUDGET || (type == RecordTypes.PAYCHECK_SETTINGS && row.str("owner_user_id") == me))
            }?.key?.id
            // Raises and paychecks keep the ids they were made with: the paycheck screen reads meaning into them.
            ?: if (type in ENTRIES) ENTRY.find(outside)?.let { it.groupValues[1].ifEmpty { it.groupValues[2] } }?.takeIf { it !in ids } else null
        return if (made == null || made == id) this else copy(ids = ids + (made to id))
    }

    // ---- What to send ----

    /**
     * Edits ready to go: new records first (in an order their links allow), deletions last. Around those,
     * a year that was reopened goes before its paychecks, and one that was closed goes after them.
     */
    fun ready(): List<Key> = edits.filter { it.value.stuck == null && it.key != PREFERENCES_KEY }.entries
        .sortedWith(compareBy({ closing(it.value) ?: if (it.value.deleted) 3 else if (it.value.create) 0 else 1 }, { ORDER.indexOf(it.key.type) }, { it.value.at }))
        .map { it.key }

    private fun closing(e: Edit): Int? {
        fun closed(cols: Map<String, JsonElement>) = (cols["closed_years"] as? JsonArray)?.size ?: 0
        if (e.create || e.deleted || "closed_years" !in e.want) return null
        return if (closed(e.want) > closed(e.base)) 4 else -1
    }

    /**
     * The columns to put on the wire. A link to a record the server doesn't have yet waits for it.
     * Null when the row can't go at all before its parent does.
     */
    fun wire(key: Key): Map<String, JsonElement>? {
        val e = edits.getValue(key)
        val refs = refColumns(key.type)
        val out = mutableMapOf<String, JsonElement>()
        for ((k, v) in e.want) {
            if (k in placeColumns(key.type)) { out[k] = accountIds(v, ::stored); continue }
            val id = if (k in refs) v.text() else null
            if (id == null) { out[k] = v; continue }
            val there = stored(id)
            if (there != null) out[k] = JsonPrimitive(there)
            else if (k == PARENT_COLUMN[key.type]) return null
            else if (edits.none { it.key.id == id && it.value.create }) out[k] = JsonNull // it was deleted before it was ever sent
        }
        return out
    }

    /** True when the bill was marked paid by someone else after this payment was entered here. */
    fun alreadyPaid(key: Key): Boolean {
        val e = edits[key] ?: return false
        val before = e.base[PAID_SO_FAR] ?: return false
        val bill = rows[Key(RecordTypes.BILL, e.want["bill_id"].text().orEmpty().let(::shown))] ?: return false
        return bill.isTrue("is_paid") && !Values.same(bill["last_paid_date"], before)
    }

    // ---- Settling what's stuck ----

    /** Keep this phone's version of a stuck edit, or let it go. */
    fun settle(key: Key, mine: Boolean): Ledger {
        val e = edits[key] ?: return this
        val row = rows[key]
        if (!mine) return when {
            e.stuck == Stuck.CLASH -> (e.want - e.clashing.toSet()).let { left ->
                if (left.isEmpty()) copy(edits = edits - key) else put(key, e.copy(want = left, base = e.base - e.clashing.toSet(), clashing = emptyList(), stuck = null))
            }
            else -> {
                // Without its parent, a child has nowhere to go.
                val orphans = edits.filter { (k, c) -> c.create && PARENT_COLUMN[k.type]?.let { c.want[it].text() } == key.id }.keys
                copy(edits = if (e.create || e.last != null) edits - key - orphans else edits - key)
            }
        }
        return when (e.stuck) {
            Stuck.CLASH -> put(key, e.copy(base = e.want.mapValues { (k, _) -> row?.get(k) ?: JsonNull }, clashing = emptyList(), stuck = null, sent = null))
            Stuck.CHANGED_THERE -> put(key, e.copy(base = row.orEmpty().filterKeys { it in columnNames(key.type) }, stuck = null))
            Stuck.PAID_THERE -> put(key, e.copy(base = emptyMap(), stuck = null))
            else -> put(key, e.copy(stuck = null, code = ""))
        }
    }

    // ---- Comparing ----

    fun put(key: Key, e: Edit): Ledger = copy(edits = edits + (key to e))

    /** Whether two values of a column mean the same, whoever wrote them down. */
    fun same(type: String, column: String, a: JsonElement?, b: JsonElement?): Boolean = when (column) {
        "files" -> plainFiles(a) == plainFiles(b)
        "categories" -> plainCategories(a) == plainCategories(b)
        in refColumns(type) -> a.text()?.let { stored(it) ?: it } == b.text()?.let { stored(it) ?: it }
        in placeColumns(type) -> Values.same(a?.let { l -> accountIds(l) { stored(it) ?: it } }, b?.let { l -> accountIds(l) { stored(it) ?: it } })
        else -> Values.same(a, b)
    }

    private fun alike(type: String, a: Map<String, JsonElement>, b: Map<String, JsonElement>) = (a.keys + b.keys).all { same(type, it, a[it], b[it]) }

    companion object {
        private val V7 = Regex("^[0-9a-f]{8}-[0-9a-f]{4}-7")
        private val ENTRY = Regex("^(?:client:(.+)|nostr:[^/]+/[^/]+/([^#].*))$")
        private const val PAID_SO_FAR = "bill.last_paid_date"
        private val ORDER = with(RecordTypes) {
            listOf(COMPANY, BANK_ACCOUNT, CREDIT_ACCOUNT, BTC_WALLET, CASH_HOLDING, GOAL, MONTHLY_BUDGET, PAYCHECK_SETTINGS, PAY_CHANGE, PAYCHECK, BILL_PAYMENT, BILL)
        }

        /** Every field spelled out, so a missing one and its default don't look like a change. */
        private fun normal(type: String, rec: JsonObject): JsonObject =
            if (type == RecordTypes.BILL) encodeRecord(type, decodeRecord<Bill>(type, rec).let { it.copy(subcategory = it.effectiveSubcategory) })
            else encodeRecord(type, decodeRecord<Any>(type, rec))

        private fun refColumns(type: String): Set<String> =
            RecordTypes.COLUMNS.getValue(type).filter { it.kind == ColKind.REF }.map { it.column }.toSet() + setOfNotNull(PARENT_COLUMN[type])

        private fun placeColumns(type: String): Set<String> =
            RecordTypes.COLUMNS.getValue(type).filter { it.kind == ColKind.PLACES }.map { it.column }.toSet()

        fun columnNames(type: String): Set<String> = RecordTypes.COLUMNS.getValue(type).map { it.column }.toSet() +
            (if (type in FILED) setOf("files") else emptySet()) + (if (type == RecordTypes.MONTHLY_BUDGET) setOf("categories") else emptySet())

        /** Columns with this app's own ids in the links; [wire] turns them into the server's. */
        private val OWN = object : Ids {
            override fun shown(serverId: String) = serverId
            override fun stored(id: String) = id
        }

        private fun columns(type: String, rec: JsonObject): Map<String, JsonElement> {
            val out = toColumns(type, rec, OWN, mutableMapOf())
            filesOf(type, rec)?.let { out["files"] = it }
            if (type == RecordTypes.MONTHLY_BUDGET) out["categories"] = JsonArray(rec.objects("categoryBudgets").map {
                buildJsonObject {
                    put("key", JsonPrimitive(it.str("key")))
                    put("target", JsonPrimitive(Values.toMoney(it["target"]) ?: "0.00"))
                    put("manual_spent", JsonPrimitive(Values.toMoney(it["manualSpent"]) ?: "0.00"))
                }
            })
            return out
        }

        private val BILL_KINDS = com.fiatlife.app.domain.model.BillGeneralCategory.entries.map { it.name }.toSet()

        private fun categoriesToApp(row: JsonObject) = JsonArray(row.objects("categories").map {
            buildJsonObject {
                put("key", it["key"] ?: JsonNull)
                put("kind", JsonPrimitive(if (it.str("key") in BILL_KINDS) "BILL" else "VARIABLE"))
                put("target", JsonPrimitive(it.str("target")?.toDoubleOrNull() ?: 0.0))
                put("manualSpent", JsonPrimitive(it.str("manual_spent")?.toDoubleOrNull() ?: 0.0))
            }
        })

        private fun plainCategories(v: JsonElement?) = (v as? JsonArray).orEmpty().filterIsInstance<JsonObject>()
            .map { Triple(it.str("key"), Values.toMoney(it["target"]), Values.toMoney(it["manual_spent"])) }.toSet()

        private val FILED = setOf(RecordTypes.BILL, RecordTypes.CREDIT_ACCOUNT, RecordTypes.PAYCHECK)

        /** The files a record names: receipts, statements with their month, or a paycheck's stub. */
        private fun filesOf(type: String, rec: JsonObject): JsonArray? {
            fun file(role: String, sha: String?, name: String? = null, meta: JsonObject? = null) = buildJsonObject {
                put("role", JsonPrimitive(role))
                put("sha256", JsonPrimitive(sha))
                if (!name.isNullOrEmpty()) put("name", JsonPrimitive(name))
                if (meta != null) put("meta", meta)
            }
            if (type == RecordTypes.PAYCHECK) {
                val sha = rec.str("attachmentHash")?.takeIf { it.isNotEmpty() } ?: return JsonArray(emptyList())
                return JsonArray(listOf(file("paystub", sha, rec.str("attachmentLabel"))))
            }
            if (type !in FILED) return null
            return JsonArray((rec["attachmentHashes"] as? JsonArray).orEmpty().map { file("attachment", it.text()) } + rec.objects("statementEntries").map {
                val added = it["addedAt"]?.jsonPrimitive?.longOrNull ?: 0L
                file("statement", it.str("hash"), it.str("label"), if (added > 0) buildJsonObject { put("added_utc", JsonPrimitive(iso(added))) } else null)
            })
        }

        private fun filesToApp(type: String, row: JsonObject): Map<String, JsonElement> {
            if (type !in FILED) return emptyMap()
            val files = row.objects("files").groupBy { it.str("role") }
            if (type == RecordTypes.PAYCHECK) {
                val f = files["paystub"]?.firstOrNull() ?: return emptyMap()
                return mapOf("attachmentHash" to f.getValue("sha256"), "attachmentLabel" to (f["name"] ?: JsonNull))
            }
            return mapOf(
                "attachmentHashes" to JsonArray(files["attachment"].orEmpty().mapNotNull { it["sha256"] }),
                "statementEntries" to JsonArray(files["statement"].orEmpty().map {
                    buildJsonObject {
                        put("hash", it.getValue("sha256"))
                        put("addedAt", JsonPrimitive(Values.fromInstant((it["meta"] as? JsonObject)?.str("added_utc")) ?: 0L))
                        put("label", JsonPrimitive(it.str("name") ?: "Statement"))
                    }
                })
            )
        }

        /** An unnamed statement shows as "Statement", which is not a new name for it. */
        private fun plainFiles(v: JsonElement?) = (v as? JsonArray).orEmpty().filterIsInstance<JsonObject>().map {
            listOf(it.str("role"), it.str("sha256"), it.str("name").takeUnless { n -> n == "Statement" }.orEmpty(), Values.fromInstant((it["meta"] as? JsonObject)?.str("added_utc")))
        }

        private fun iso(ms: Long) = Instant.ofEpochMilli(ms).toString()
    }
}

internal val JsonObject.version: Long get() = (this["version"] as? JsonPrimitive)?.longOrNull ?: 0L
