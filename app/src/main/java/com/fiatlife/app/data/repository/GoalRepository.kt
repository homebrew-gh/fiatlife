package com.fiatlife.app.data.repository

import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.RecordTypes.GOAL
import com.fiatlife.app.domain.model.FinancialGoal
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import java.util.UUID
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class GoalRepository @Inject constructor(private val store: RecordStore) {

    fun getAllGoals(): Flow<List<FinancialGoal>> = store.watch<FinancialGoal>(GOAL).map { list -> list.sortedBy { it.name.lowercase() } }.decodeOnBackground()

    /** [was] is the copy the screen started from, so only what the person changed is saved. */
    suspend fun saveGoal(goal: FinancialGoal, was: FinancialGoal? = null): FinancialGoal {
        val now = System.currentTimeMillis()
        val saved = goal.copy(id = goal.id.ifEmpty { UUID.randomUUID().toString() }, name = goal.name.trim(), updatedAt = now, createdAt = goal.createdAt.takeIf { it > 0 } ?: now)
        store.save(GOAL, saved, was?.takeIf { it.id == saved.id })
        return saved
    }

    suspend fun updateGoalProgress(goalId: String, newAmount: Double) {
        store.get<FinancialGoal>(GOAL, goalId)?.let { saveGoal(it.copy(currentAmount = newAmount)) }
    }

    suspend fun deleteGoal(goal: FinancialGoal) = store.delete(GOAL, goal.id)
}
