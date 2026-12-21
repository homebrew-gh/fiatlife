package com.fiatlife.app.data.repository

import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.RecordTypes.MONTHLY_BUDGET
import com.fiatlife.app.domain.model.BudgetConfig
import com.fiatlife.app.domain.model.mergeBudget
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import javax.inject.Inject
import javax.inject.Singleton

/** The household's one budget. Everyone edits it, and edits made at the same time add up. */
@Singleton
class BudgetRepository @Inject constructor(private val store: RecordStore) {

    fun getBudgetConfig(): Flow<BudgetConfig?> = store.watch<BudgetConfig>(MONTHLY_BUDGET).map { it.firstOrNull() }.decodeOnBackground()

    /** Put what changed between [was] and [now] onto the budget as it is by now. */
    suspend fun saveBudgetConfig(now: BudgetConfig, was: BudgetConfig) {
        val current = getBudgetConfig().first()
        store.save(MONTHLY_BUDGET, if (current == null) now else mergeBudget(current, was, now).copy(id = current.id))
    }
}
