package com.fiatlife.app.ui.viewmodel

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.fiatlife.app.data.repository.stateWhileSubscribed
import com.fiatlife.app.data.server.ApiError
import com.fiatlife.app.data.server.Edit
import com.fiatlife.app.data.server.Key
import com.fiatlife.app.data.server.Ledger
import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.RecordTypes
import com.fiatlife.app.data.server.ServerSession
import com.fiatlife.app.data.server.Stuck
import com.fiatlife.app.data.server.Syncer
import com.fiatlife.app.data.server.Unreachable
import com.fiatlife.app.data.server.explain
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import javax.inject.Inject

/** One field two people changed. */
data class Difference(val field: String, val mine: String, val theirs: String)

/** A change made on this phone that needs the person to choose. */
data class StuckChange(val key: Key, val name: String, val what: String, val differences: List<Difference>, val keep: String, val drop: String)

@HiltViewModel
class StuckViewModel @Inject constructor(private val store: RecordStore, private val session: ServerSession, private val syncer: Syncer) : ViewModel() {
    val changes: StateFlow<List<StuckChange>?> = store.ledger.map { l -> l.edits.filterValues { it.stuck != null }.map { (k, e) -> describe(l, k, e) } }
        .stateWhileSubscribed(viewModelScope, null)
    val problem = MutableStateFlow<String?>(null)

    fun keepMine(key: Key) = settle { store.keepMine(session.http() ?: return@settle, key) }
    fun useTheirs(key: Key) = settle { store.settle(key, mine = false) }

    private fun settle(work: suspend () -> Unit) {
        problem.value = null
        viewModelScope.launch {
            try {
                work()
                syncer.request()
            } catch (e: Unreachable) {
                problem.value = e.explain()
            } catch (e: ApiError) {
                problem.value = "Your server didn't accept that (${words(e.code.ifEmpty { e.status.toString() })})."
            }
        }
    }
}

private val KINDS = mapOf(
    RecordTypes.COMPANY to "Company", RecordTypes.BILL to "Bill", RecordTypes.BILL_PAYMENT to "Payment", RecordTypes.CREDIT_ACCOUNT to "Card or loan",
    RecordTypes.BANK_ACCOUNT to "Account", RecordTypes.BTC_WALLET to "Bitcoin wallet", RecordTypes.CASH_HOLDING to "Cash", RecordTypes.GOAL to "Goal",
    RecordTypes.MONTHLY_BUDGET to "Budget", RecordTypes.PAYCHECK_SETTINGS to "Paycheck settings", RecordTypes.PAY_CHANGE to "Raise", RecordTypes.PAYCHECK to "Logged paycheck"
)

private fun words(s: String) = s.removeSuffix("_utc").replace('_', ' ')

private fun JsonElement?.plain(): String? = (this as? JsonPrimitive)?.contentOrNull

/** What a stuck edit is about, in words. */
internal fun describe(l: Ledger, key: Key, e: Edit): StuckChange {
    val now = l.rows[key] ?: e.last ?: JsonObject(emptyMap())
    val row = JsonObject(now + e.want)
    fun named(id: String?, type: String) = l.view[Key(type, l.shown(id.orEmpty()))]?.get("name").plain()
    val name = when (key.type) {
        RecordTypes.BILL_PAYMENT -> listOfNotNull(named(row["bill_id"].plain(), RecordTypes.BILL), row["paid_date"].plain(), row["amount"].plain()?.let { "$$it" }).joinToString(", ")
        RecordTypes.PAYCHECK -> row["pay_date"].plain().orEmpty()
        RecordTypes.PAY_CHANGE -> row["effective_date"].plain().orEmpty()
        else -> row["name"].plain().orEmpty()
    }.ifBlank { null }
    fun shown(column: String, v: JsonElement?): String = when {
        v == null || v is JsonNull -> "Empty"
        v is JsonArray -> "${v.size} item${if (v.size == 1) "" else "s"}"
        v is JsonObject -> "Changed"
        v.plain() == "true" -> "Yes"
        v.plain() == "false" -> "No"
        column.endsWith("_id") -> v.plain()?.let(l::shown).let { id -> l.view.entries.firstOrNull { it.key.id == id }?.value?.get("name").plain() } ?: "Another record"
        else -> v.plain().orEmpty().ifEmpty { "Empty" }
    }
    val (what, keep, drop) = when (e.stuck) {
        Stuck.DELETED_THERE -> Triple("You changed this here, and it was deleted elsewhere.", "Bring it back", "Leave it deleted")
        Stuck.CHANGED_THERE -> Triple("You deleted this here, and it was changed elsewhere.", "Delete it", "Keep it")
        Stuck.PAID_THERE -> Triple("You recorded this payment here, and the bill was already marked paid elsewhere.", "Record it too", "Drop this payment")
        Stuck.REFUSED -> Triple("Your server didn't accept this change (${words(e.code)}).", "Try again", "Undo my change")
        else -> Triple("This was changed here and elsewhere.", "Keep mine", "Use theirs")
    }
    val differences = e.clashing.map { c -> Difference(words(c).removeSuffix(" id").replaceFirstChar(Char::uppercase), shown(c, e.want[c]), shown(c, now[c])) }
    return StuckChange(key, listOfNotNull(KINDS[key.type] ?: "Settings", name).joinToString(": "), what, differences, keep, drop)
}
