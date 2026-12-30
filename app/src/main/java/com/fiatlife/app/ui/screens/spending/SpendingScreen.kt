package com.fiatlife.app.ui.screens.spending

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.DoneAll
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.fiatlife.app.domain.model.Txn
import com.fiatlife.app.domain.model.byDay
import com.fiatlife.app.domain.model.categoryNames
import com.fiatlife.app.ui.components.AppCard
import com.fiatlife.app.ui.components.EmptyState
import com.fiatlife.app.ui.components.LocalRecordsHere
import com.fiatlife.app.ui.components.formatCurrency
import com.fiatlife.app.ui.navigation.PersonBar
import com.fiatlife.app.ui.screens.budget.BudgetScreen
import com.fiatlife.app.ui.viewmodel.TransactionFilter
import com.fiatlife.app.ui.viewmodel.TransactionsState
import com.fiatlife.app.ui.viewmodel.TransactionsViewModel
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.util.Locale

/** Bank transactions, and the budget they count toward. Without any from a bank there is only the budget. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SpendingScreen(viewModel: TransactionsViewModel = hiltViewModel()) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val budget by viewModel.showBudget.collectAsStateWithLifecycle()

    if (!state.fromBank) {
        BudgetScreen()
        return
    }
    Column(Modifier.fillMaxSize()) {
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 12.dp)) {
            listOf("Transactions", "Budget").forEachIndexed { i, label ->
                SegmentedButton(
                    selected = budget == (i == 1),
                    onClick = { viewModel.showBudget.value = i == 1 },
                    shape = SegmentedButtonDefaults.itemShape(index = i, count = 2)
                ) { Text(label) }
            }
        }
        if (budget) {
            BudgetScreen(Modifier.weight(1f))
        } else {
            PersonBar()
            Filters(state, viewModel::filter)
            Transactions(state, viewModel, Modifier.weight(1f))
        }
    }
    state.open?.let { SortingSheet(it, state, viewModel) }
}

@Composable
private fun Filters(state: TransactionsState, onFilter: ((TransactionFilter) -> TransactionFilter) -> Unit) {
    val f = state.filter
    var searching by rememberSaveable { mutableStateOf(false) }
    var choosing by remember { mutableStateOf(false) }

    Row(
        modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        FilterChip(selected = !f.needsLook, onClick = { onFilter { it.copy(needsLook = false) } }, label = { Text("All") })
        FilterChip(selected = f.needsLook, onClick = { onFilter { it.copy(needsLook = true) } }, label = { Text("Needs a look (${state.needLook})") })
        if (state.accounts.size > 1) Box {
            FilterChip(
                selected = f.account != null,
                onClick = { choosing = true },
                label = { Text(state.accounts.firstOrNull { it.first == f.account }?.second ?: "Account") },
                trailingIcon = { Icon(Icons.Filled.ArrowDropDown, contentDescription = null, Modifier.size(18.dp)) }
            )
            DropdownMenu(expanded = choosing, onDismissRequest = { choosing = false }) {
                (listOf<Pair<String?, String>>(null to "Every account") + state.accounts).forEach { (id, name) ->
                    DropdownMenuItem(text = { Text(name) }, onClick = { choosing = false; onFilter { it.copy(account = id) } })
                }
            }
        }
        IconButton(onClick = { searching = !searching; if (!searching) onFilter { it.copy(search = "") } }) {
            Icon(if (searching) Icons.Filled.Close else Icons.Filled.Search, contentDescription = if (searching) "Stop searching" else "Search")
        }
    }
    if (searching) {
        val focus = remember { FocusRequester() }
        // Kept here so that typing doesn't wait for the list.
        var text by rememberSaveable { mutableStateOf(f.search) }
        OutlinedTextField(
            value = text,
            onValueChange = { v -> text = v; onFilter { it.copy(search = v) } },
            placeholder = { Text("Name or description") },
            singleLine = true,
            shape = MaterialTheme.shapes.medium,
            modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, bottom = 8.dp).focusRequester(focus)
        )
        LaunchedEffect(Unit) { if (text.isEmpty()) focus.requestFocus() }
    }
}

@Composable
private fun Transactions(state: TransactionsState, viewModel: TransactionsViewModel, modifier: Modifier) {
    val names = remember(state.people) { categoryNames(state.people) }
    val days = remember(state.list) { byDay(state.list) }
    LazyColumn(modifier = modifier.fillMaxSize(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp)) {
        if (days.isEmpty()) item {
            if (state.filter == TransactionFilter(needsLook = true)) EmptyState(Icons.Filled.DoneAll, "All sorted", "Every transaction has a category.")
            else {
                val records = LocalRecordsHere.current
                EmptyState(Icons.Filled.Search, "Nothing here", "No transaction fits these filters.") {
                    Button(onClick = { viewModel.filter { TransactionFilter() }; records.showEveryone() }) { Text("Clear filters") }
                }
            }
        }
        items(days, key = { it.first.toString() }) { (day, list) ->
            Text(
                dayName(day),
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(start = 4.dp, top = 16.dp, bottom = 8.dp)
            )
            AppCard {
                list.forEachIndexed { i, t ->
                    if (i > 0) HorizontalDivider(Modifier.padding(horizontal = 16.dp))
                    TransactionRow(t, names, state.bills) { viewModel.open(t.id) }
                }
            }
        }
        item {
            Column(Modifier.fillMaxWidth().padding(top = 12.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                TextButton(onClick = viewModel::showEarlier, enabled = !state.busy) {
                    Text(if (state.busy && state.open == null) "Loading…" else "Show ${state.earlier.month.getDisplayName(TextStyle.FULL, Locale.US)}")
                }
                if (state.open == null) state.problem?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
            }
        }
    }
}

@Composable
private fun TransactionRow(t: Txn, names: Map<String, String>, bills: Map<String, String>, onClick: () -> Unit) {
    Row(
        modifier = Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(Modifier.weight(1f).padding(end = 12.dp)) {
            Text(t.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.height(2.dp))
            when {
                t.suggestedBillName != null -> Ask("${t.suggestedBillName} bill?")
                t.oldPrice != null -> Ask("${t.billId?.let(bills::get) ?: "Bill"}: new price?")
                t.category == null -> Ask("Pick a category")
                else -> Text(
                    listOfNotNull(
                        t.billId?.let(bills::get) ?: t.splits?.joinToString(", ") { names[it.category] ?: it.category } ?: names[t.category] ?: t.category,
                        if (t.billAuto) "paid automatically" else null,
                        if (t.pending) "pending" else null
                    ).joinToString(", "),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
        Text(signed(t.amount), style = MaterialTheme.typography.bodyLarge, color = if (t.amount > 0) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface)
    }
}

@Composable
private fun Ask(text: String) = Surface(shape = MaterialTheme.shapes.small, color = MaterialTheme.colorScheme.tertiaryContainer) {
    Text(text, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onTertiaryContainer, modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp))
}

internal fun signed(amount: Double) = if (amount > 0) "+${amount.formatCurrency()}" else amount.formatCurrency()

private val DAY = DateTimeFormatter.ofPattern("EEEE, MMMM d", Locale.US)

private fun dayName(day: LocalDate, today: LocalDate = LocalDate.now()) = when (day) {
    today -> "Today"
    today.minusDays(1) -> "Yesterday"
    else -> day.format(DAY)
}
