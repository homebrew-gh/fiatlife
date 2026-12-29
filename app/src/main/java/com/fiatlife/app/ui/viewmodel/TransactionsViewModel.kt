package com.fiatlife.app.ui.viewmodel

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.fiatlife.app.data.repository.BillRepository
import com.fiatlife.app.data.repository.stateWhileSubscribed
import com.fiatlife.app.data.server.ApiError
import com.fiatlife.app.data.server.BankFeed
import com.fiatlife.app.data.server.HouseholdView
import com.fiatlife.app.data.server.Syncer
import com.fiatlife.app.data.server.Unreachable
import com.fiatlife.app.data.server.explain
import com.fiatlife.app.domain.model.BillName
import com.fiatlife.app.domain.model.HIDDEN_CATEGORY
import com.fiatlife.app.domain.model.LinkRole
import com.fiatlife.app.domain.model.LinkTargets
import com.fiatlife.app.domain.model.Txn
import com.fiatlife.app.domain.model.TxnPart
import com.fiatlife.app.domain.model.nextToLookAt
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.time.YearMonth
import javax.inject.Inject

data class TransactionFilter(val needsLook: Boolean = false, val account: String? = null, val search: String = "") {
    fun fits(t: Txn): Boolean = (!needsLook || t.needsLook) && (account == null || t.accountId == account) &&
        (search.isBlank() || search.trim().let { q -> listOf(t.name, t.description, t.merchant).any { it.contains(q, ignoreCase = true) } })
}

data class TransactionsState(
    /** False until the bank's transactions have come in at all. */
    val fromBank: Boolean = false,
    val ready: Boolean = false,
    /** Newest first, filtered. */
    val list: List<Txn> = emptyList(),
    val needLook: Int = 0,
    val accounts: List<Pair<String, String>> = emptyList(),
    val people: List<Pair<String, String>> = emptyList(),
    val filter: TransactionFilter = TransactionFilter(),
    /** The month that "show more" would fetch. */
    val earlier: YearMonth = YearMonth.now(),
    /** The transaction being sorted. */
    val open: Txn? = null,
    /** Names of bills, for a transaction that paid one. */
    val bills: Map<String, String> = emptyMap(),
    /** Bills to pick from, for a payment that names none. */
    val payable: List<BillName> = emptyList(),
    /** Whether CypherLog is connected, so its businesses and projects can be linked. */
    val cypherLog: Boolean = false,
    val busy: Boolean = false,
    val problem: String? = null
)

@HiltViewModel
class TransactionsViewModel @Inject constructor(
    private val bank: BankFeed,
    private val syncer: Syncer,
    view: HouseholdView,
    bills: BillRepository
) : ViewModel() {
    private val filter = MutableStateFlow(TransactionFilter())
    /** Months before last month, fetched on request and not kept on the phone. */
    private val older = MutableStateFlow<Map<YearMonth, List<Txn>>>(emptyMap())
    private val work = MutableStateFlow(Work())

    private data class Work(val open: String? = null, val busy: Boolean = false, val problem: String? = null)

    private val all = combine(bank.copy, older) { copy, more -> copy?.transactions.orEmpty() + more.toSortedMap(reverseOrder()).values.flatten() }

    val state: StateFlow<TransactionsState> = combine(
        combine(bank.copy, view.shownTransactions(all), older, ::Triple),
        combine(view.people, bills.getAllBills(), ::Pair),
        filter, work
    ) { (copy, shown, more), (people, allBills), f, w ->
        TransactionsState(
            fromBank = copy?.hasAny == true,
            ready = copy != null,
            list = shown.filter(f::fits),
            needLook = shown.count { it.needsLook },
            accounts = shown.map { it.accountId to it.accountName }.distinctBy { it.first }.sortedBy { it.second },
            people = people.map { it.id to it.name },
            filter = f,
            earlier = (more.keys.minOrNull() ?: YearMonth.now().minusMonths(1)).minusMonths(1),
            open = shown.firstOrNull { it.id == w.open },
            bills = allBills.associate { it.id to it.name },
            payable = allBills.filterNot { it.isCancelled }.map { BillName(it.id, it.name) }.sortedBy { it.name.lowercase() },
            cypherLog = copy?.cypherLog == true,
            busy = w.busy,
            problem = w.problem
        )
    }.flowOn(Dispatchers.Default).stateWhileSubscribed(viewModelScope, TransactionsState())

    /** Whether the page shows the budget in place of the transactions. */
    val showBudget = MutableStateFlow(false)

    init {
        // Another screen asked for what needs a look.
        viewModelScope.launch {
            bank.wanted.filterNotNull().collect {
                bank.wanted.value = null
                showBudget.value = false
                filter.value = TransactionFilter(needsLook = true)
                work.value = Work(open = it.transaction)
            }
        }
    }

    fun filter(change: (TransactionFilter) -> TransactionFilter) = filter.update(change)
    fun open(id: String?) { work.value = Work(open = id) }

    fun showEarlier() {
        val month = state.value.earlier
        act { older.update { it + (month to bank.month(month)) } }
    }

    fun categorize(t: Txn, category: String, always: Boolean) = settle(t) { bank.categorize(t, category, always) }
    fun leaveOut(t: Txn) = settle(t) { bank.categorize(t, HIDDEN_CATEGORY) }
    fun split(t: Txn, parts: List<TxnPart>) = settle(t) { bank.split(t.id, parts) }
    fun joinAgain(t: Txn) = act { bank.split(t.id, emptyList()); again(t) }

    /** [bill] null: it paid none. The bill itself changes too, so everything is synced. */
    fun setBill(t: Txn, bill: String?) = act {
        bank.setBill(t.id, bill)
        again(t)
        syncer.run()
        // What it paid is settled, unless it came to another price. Without a bill it still needs a category, so it stays open.
        if (bill != null && state.value.list.firstOrNull { it.id == t.id }?.oldPrice == null) moveOn(t)
    }

    /** Whether the bill it paid costs that much from now on. */
    fun setPrice(t: Txn, update: Boolean) = act {
        bank.setPrice(t.id, update)
        again(t)
        syncer.run()
    }

    fun link(t: Txn, role: LinkRole, ref: String?, always: Boolean) = act(::linkProblem) { bank.link(t, role, ref, always); again(t) }

    /** What CypherLog has to pick from, or null when the server can't be asked. */
    suspend fun targets(role: LinkRole, text: String): LinkTargets? = try {
        bank.targets(role, text)
    } catch (_: Unreachable) { null } catch (_: ApiError) { null }

    private fun settle(t: Txn, change: suspend () -> Unit) = act {
        val next = nextToLookAt(state.value.list, t.id)?.id
        change()
        again(t)
        moveOn(t, next)
    }

    private fun moveOn(t: Txn, next: String? = nextToLookAt(state.value.list, t.id)?.id) = work.update { if (it.open == t.id) it.copy(open = next) else it }

    /** The copy on the phone is fetched after each change; a month from before it is fetched here. */
    private suspend fun again(t: Txn) {
        val month = runCatching { YearMonth.parse(t.date.take(7)) }.getOrNull()?.takeIf { it in older.value } ?: return
        try { older.update { it + (month to bank.month(month)) } } catch (_: Unreachable) { }
    }

    private fun linkProblem(e: ApiError) = when (e.status) {
        409 -> "CypherLog isn't answering, so nothing was linked. Try again in a moment."
        400 -> "That can't be linked to this payment. It may be private in CypherLog while this account is shared, or it was removed there."
        else -> refused(e)
    }

    private fun refused(e: ApiError) = "Your server didn't accept that (${e.code.ifEmpty { e.status.toString() }})."

    private fun act(explain: (ApiError) -> String = ::refused, change: suspend () -> Unit) {
        if (work.value.busy) return
        work.update { it.copy(busy = true, problem = null) }
        viewModelScope.launch {
            val problem = try {
                change()
                null
            } catch (e: Unreachable) {
                e.explain()
            } catch (e: ApiError) {
                explain(e)
            }
            work.update { it.copy(busy = false, problem = problem) }
        }
    }
}
