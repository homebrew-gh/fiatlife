package com.fiatlife.app.data.server

import com.fiatlife.app.data.repository.SalaryRepository
import com.fiatlife.app.domain.model.*
import com.fiatlife.app.ui.viewmodel.SalaryViewModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test

/** Trying a different paycheck changes nothing until it is saved. */
@OptIn(ExperimentalCoroutinesApi::class)
class ModelTabTest {
    private val shelf = object : AccountShelf {
        override fun read(): String? = null
        override fun write(value: String) = true
    }

    @Before fun start() = Dispatchers.setMain(Dispatchers.Default)
    @After fun stop() = Dispatchers.resetMain()

    @Test fun `what is tried is saved only when asked`() = runBlocking<Unit> {
        val store = RecordStore(MemoryShelf(), MemoryAttachments())
        store.enter("me", "home")
        val repository = SalaryRepository(store)
        repository.saveSalaryConfig(SalaryConfig(id = "11111111-1111-4111-8111-111111111111", hourlyRate = 50.0, state = "PA"))
        suspend fun saved() = repository.getSalaryConfig().first()!!
        val screen = SalaryViewModel(repository, HouseholdView(ServerSession(shelf, store, allowHttp = true) {}, store))
        withTimeout(10_000) { screen.state.first { it.trial.hourlyRate == 50.0 } }

        screen.updateHourlyRate(60.0)
        screen.updateOvertimeHours(10.0)
        screen.showAddDeduction(isPreTax = true)
        screen.saveDeduction(Deduction(name = "401k", amount = 10.0, isPercentage = true))
        delay(1_200) // longer than the screen waits before it saves an edit
        val tried = screen.state.value
        assertTrue(tried.isTrying)
        assertEquals(60.0 * 80 + 60.0 * 1.5 * 10, tried.trialCalculation.grossPay, 0.01)
        assertEquals("the real paycheck", 4_000.0, tried.calculation.grossPay, 0.01)
        assertEquals(listOf<Any>(50.0, 0.0, 0), saved().let { listOf<Any>(it.hourlyRate, it.overtimeHours, it.preTaxDeductions.size) })

        screen.resetTrial()
        assertEquals(4_000.0, screen.state.value.trialCalculation.grossPay, 0.01)
        assertFalse(screen.state.value.isTrying)

        screen.updateHourlyRate(55.0)
        screen.saveTrial()
        withTimeout(10_000) { repository.getSalaryConfig().first { it?.hourlyRate == 55.0 } }
        assertFalse(screen.state.value.isTrying)
        assertEquals(4_400.0, screen.state.value.calculation.grossPay, 0.01)
    }
}
