package com.fiatlife.app.ui.screens.salary

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.fiatlife.app.domain.model.PaycheckLogEntry
import com.fiatlife.app.domain.model.isBonusCheck
import com.fiatlife.app.ui.components.MoneyText
import com.fiatlife.app.ui.components.SectionCard
import com.fiatlife.app.ui.components.formatCurrency
import com.fiatlife.app.ui.viewmodel.HouseholdPayState
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** Everyone's pay side by side, or another person's: only what each of them shares, and only to read. Mirrors web `HouseholdPay.tsx`. */
@Composable
fun HouseholdPay(state: HouseholdPayState, onOpenMine: () -> Unit) {
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        item {
            Card(Modifier.fillMaxWidth(), shape = MaterialTheme.shapes.extraLarge, colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer)) {
                Column(Modifier.padding(24.dp)) {
                    Text("Take-home this month", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onPrimaryContainer)
                    MoneyText(state.people.sumOf { it.month }, style = MaterialTheme.typography.headlineMedium, color = MaterialTheme.colorScheme.onPrimaryContainer)
                }
            }
        }
        items(state.people, key = { it.id }) { p ->
            SectionCard(title = p.name) {
                if (!p.shared) Text("Nothing shared", color = MaterialTheme.colorScheme.onSurfaceVariant)
                else Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Figure("This month", p.month)
                    Figure("${state.year} gross", p.gross)
                    Figure("${state.year} take-home", p.net)
                }
            }
        }
        item { Text("Yearly figures come from logged paychecks.", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        if (state.one) {
            val logs = state.people.firstOrNull()?.logs.orEmpty()
            if (logs.isNotEmpty()) item { LoggedPaychecks(logs) }
        } else item {
            Button(onClick = onOpenMine, modifier = Modifier.fillMaxWidth()) { Text("Open my paychecks") }
        }
    }
}

@Composable
private fun LoggedPaychecks(logs: List<PaycheckLogEntry>) = SectionCard(title = "Logged paychecks") {
    val day = SimpleDateFormat("MMM d, yyyy", Locale.getDefault())
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { logs.sortedByDescending { it.payDate }.forEach { Figure(day.format(Date(it.payDate)) + if (it.isBonusCheck) ", bonus check" else "", it.netPay) } }
}

@Composable
private fun Figure(label: String, amount: Double) = Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
    Text(label, style = MaterialTheme.typography.bodyMedium)
    Text(amount.formatCurrency(), style = MaterialTheme.typography.bodyMedium)
}
