package com.fiatlife.app.ui.viewmodel

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.fiatlife.app.data.repository.stateWhileSubscribed
import com.fiatlife.app.data.server.HouseholdView
import com.fiatlife.app.data.server.Person
import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.Syncer
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch
import javax.inject.Inject

data class MainAppState(
    val isConnected: Boolean = false,
    val hasData: Boolean = false,
    val isSyncing: Boolean = false,
    /** Changes on this phone the server hasn't got yet. */
    val waiting: Int = 0,
    /** Changes that need the person to choose. */
    val stuck: Int = 0,
    val problem: String? = null,
    val people: List<Person> = emptyList(),
    /** Whose figures are shown: a user id, or null for everyone's. */
    val person: String? = null,
    val me: String = ""
)

@HiltViewModel
class MainAppViewModel @Inject constructor(
    private val syncer: Syncer,
    private val store: RecordStore,
    private val view: HouseholdView
) : ViewModel() {

    val state: StateFlow<MainAppState> = combine(syncer.state, store.ledger, view.people, view.person) { sync, ledger, people, person ->
        MainAppState(
            isConnected = sync.reached,
            hasData = ledger.cursor != null,
            isSyncing = sync.busy,
            waiting = ledger.edits.count { it.value.stuck == null },
            stuck = ledger.edits.count { it.value.stuck != null },
            problem = sync.problem,
            people = people,
            person = person,
            me = view.me
        )
    }.stateWhileSubscribed(viewModelScope, MainAppState())

    fun sync() { viewModelScope.launch { syncer.run(people = true) } }

    fun show(person: String?) = view.show(person)
}
