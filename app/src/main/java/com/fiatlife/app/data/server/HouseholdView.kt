package com.fiatlife.app.data.server

import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import com.fiatlife.app.domain.model.Txn

data class Person(val id: String, val name: String)

/** Whose records the screens show: everyone's, or one person's (SCHEMA §1.6). Mirrors web `lib/view.tsx`. */
class HouseholdView(private val session: ServerSession, private val store: RecordStore) {
    private val chosen = MutableStateFlow<String?>(null)

    /** Everyone in the household, the signed-in person first. */
    val people: Flow<List<Person>> = session.account.map { a ->
        a.members.map { Person(it.user_id, it.display_name.ifBlank { it.username }) }.sortedByDescending { it.id == a.userId }
    }.distinctUntilChanged()

    val me: String get() = session.account.value.userId

    /** A person's user id, or null for everyone. */
    val person: Flow<String?> = combine(chosen, people) { c, ps -> c?.takeIf { ps.size > 1 && ps.any { p -> p.id == c } } }.distinctUntilChanged()

    fun show(person: String?) { chosen.value = person }

    /** [list], less what the chosen view leaves out. A joint record counts only in the combined view. */
    fun <T> shown(type: String, list: Flow<List<T>>, id: (T) -> String): Flow<List<T>> = combine(list, person, store.ledger) { all, who, ledger ->
        if (who == null) all else all.filter { ledger.person(Key(type, id(it))) == who }
    }.distinctUntilChanged()

    /** [list], less what's on accounts the chosen view leaves out. */
    fun shownTransactions(list: Flow<List<Txn>>): Flow<List<Txn>> = combine(list, person, store.ledger) { all, who, ledger ->
        if (who == null) all else all.filter { t -> listOf(RecordTypes.BANK_ACCOUNT, RecordTypes.CREDIT_ACCOUNT).any { ledger.person(Key(it, t.accountId)) == who } }
    }.distinctUntilChanged()
}
