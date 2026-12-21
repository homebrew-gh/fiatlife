package com.fiatlife.app.data.notification

import android.content.Context
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.intPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import androidx.hilt.work.HiltWorker
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters
import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.RecordTypes
import com.fiatlife.app.data.server.Syncer
import com.fiatlife.app.domain.model.Bill
import com.fiatlife.app.domain.model.CreditAccount
import dagger.assisted.Assisted
import dagger.assisted.AssistedInject
import kotlinx.coroutines.flow.first
import java.util.Calendar
import java.time.LocalDate
import javax.inject.Inject

/** One store for the whole app: two open on the same file is an error. */
internal val Context.notifPrefsStore by preferencesDataStore(name = "bill_notif_prefs")

val KEY_NOTIF_ENABLED = booleanPreferencesKey("bill_notif_enabled")
val KEY_NOTIF_DETAIL_LEVEL = stringPreferencesKey("bill_notif_detail_level")
val KEY_NOTIF_DAYS_BEFORE = intPreferencesKey("bill_notif_days_before")
/** Comma-separated reminder days, e.g. "1,3,7". If missing, falls back to KEY_NOTIF_DAYS_BEFORE. */
val KEY_NOTIF_REMINDER_DAYS = stringPreferencesKey("bill_notif_reminder_days")

fun parseReminderDays(prefs: Preferences): Set<Int> {
    val csv = prefs[KEY_NOTIF_REMINDER_DAYS]
    if (!csv.isNullOrBlank()) {
        return csv.split(",").mapNotNull { it.trim().toIntOrNull() }.filter { it in 0..30 }.toSet()
    }
    val single = prefs[KEY_NOTIF_DAYS_BEFORE] ?: 3
    return setOf(single.coerceIn(1, 14))
}

enum class NotifDetailLevel { PRIVATE, DETAILED }

/** What to remind the person of today: a [bill], or a card or loan [account] that has no bill of its own. */
data class DueReminder(val days: Int, val bill: Bill? = null, val account: CreditAccount? = null)

/** Picks today's reminders from the phone's copy, after asking the server what changed. */
class ReminderPicker @Inject constructor(private val syncer: Syncer, private val store: RecordStore) {
    /** [reminderDays]: how many days before a due date to remind. */
    suspend fun pick(reminderDays: Set<Int>, now: Long = System.currentTimeMillis()): List<DueReminder> {
        store.open()
        // Paid or changed elsewhere since? With no answer, the phone's own copy still reminds.
        syncer.run()
        return due(reminderDays, now)
    }

    private suspend fun due(reminderDays: Set<Int>, now: Long): List<DueReminder> {
        val out = mutableListOf<DueReminder>()
        val bills = store.all<Bill>(RecordTypes.BILL)
        val creditAccounts = store.all<CreditAccount>(RecordTypes.CREDIT_ACCOUNT)
        val accountsById = creditAccounts.associateBy { it.id }

        val todayStart = startOfDay(now)
        val today = java.time.Instant.ofEpochMilli(now).atZone(java.time.ZoneId.systemDefault()).toLocalDate()

        for (bill in bills) {
            if (bill.isCancelled) continue
            // Someone else pays it.
            if (bill.coverage == "full") continue
            if (bill.isPaidForCurrentCycle(now)) continue
            // Match UI: don't remind for credit/loan with $0 balance (nothing due to pay).
            if (bill.isCreditOrLoan()) {
                val balance = bill.linkedCreditAccountId?.let { accountsById[it]?.currentBalance }
                    ?: bill.creditCardDetails?.currentBalance ?: 0.0
                if (balance <= 0.0) continue
            }

            val nextDue = bill.nextDueDateMillis(now) ?: continue
            val daysUntil = ((nextDue - todayStart) / 86_400_000L).toInt()
            if (daysUntil in reminderDays) {
                out += DueReminder(daysUntil, bill = bill)
            }
        }

        // Debt/credit accounts not linked to a bill: payment due reminders
        for (account in creditAccounts) {
            if (account.linkedBillId != null) continue
            if (account.effectiveMonthlyPayment() <= 0) continue
            // A day past the end of a month means its last day.
            fun dueIn(month: java.time.YearMonth) = month.atDay(account.dueDay.coerceIn(1, month.lengthOfMonth()))
            val thisMonth = java.time.YearMonth.from(today)
            val nextDue = dueIn(thisMonth).takeUnless { it.isBefore(today) } ?: dueIn(thisMonth.plusMonths(1))
            val daysUntil = java.time.temporal.ChronoUnit.DAYS.between(today, nextDue).toInt()
            if (daysUntil in reminderDays) {
                out += DueReminder(daysUntil, account = account)
            }
        }
        return out
    }

    /** Midnight in ms, same reference as the screens use for "days until due". */
    private fun startOfDay(now: Long): Long = Calendar.getInstance().apply {
        timeInMillis = now
        set(Calendar.HOUR_OF_DAY, 0); set(Calendar.MINUTE, 0); set(Calendar.SECOND, 0); set(Calendar.MILLISECOND, 0)
    }.timeInMillis
}

@HiltWorker
class BillReminderWorker @AssistedInject constructor(
    @Assisted appContext: Context,
    @Assisted workerParams: WorkerParameters,
    private val picker: ReminderPicker,
    private val notificationManager: BillNotificationManager
) : CoroutineWorker(appContext, workerParams) {

    override suspend fun doWork(): Result {
        val prefs = applicationContext.notifPrefsStore.data.first()
        val enabled = prefs[KEY_NOTIF_ENABLED] ?: false
        if (!enabled) return Result.success()

        val detailStr = prefs[KEY_NOTIF_DETAIL_LEVEL] ?: NotifDetailLevel.PRIVATE.name
        val detailed = detailStr == NotifDetailLevel.DETAILED.name
        val reminderDays = parseReminderDays(prefs)

        for (due in picker.pick(reminderDays)) {
            due.bill?.let { notificationManager.showBillReminder(it, due.days, detailed) }
            due.account?.let { notificationManager.showDebtReminder(it.name, it.effectiveMonthlyPayment(), due.days, it.id, detailed) }
        }
        return Result.success()
    }
}
