package com.fiatlife.app.ui.screens.spending

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.fiatlife.app.domain.model.BillName
import com.fiatlife.app.domain.model.CategoryGroup
import com.fiatlife.app.domain.model.HIDDEN_CATEGORY
import com.fiatlife.app.domain.model.LinkRole
import com.fiatlife.app.domain.model.LinkTargets
import com.fiatlife.app.domain.model.SPLIT_CATEGORY
import com.fiatlife.app.domain.model.Txn
import com.fiatlife.app.domain.model.TxnPart
import com.fiatlife.app.domain.model.categoryGroups
import com.fiatlife.app.domain.model.centsLeft
import com.fiatlife.app.domain.model.coversManyPayees
import com.fiatlife.app.ui.components.Choice
import com.fiatlife.app.ui.components.CurrencyTextField
import com.fiatlife.app.ui.components.formatCurrency
import com.fiatlife.app.ui.viewmodel.TransactionsState
import com.fiatlife.app.ui.viewmodel.TransactionsViewModel
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale

private val DATE = DateTimeFormatter.ofPattern("MMM d", Locale.US)

private val SAYS = mapOf(
    "person" to "You or someone in your household chose this.",
    "rule" to "A merchant rule set this.",
    "agent" to "Your agent set this.",
    "match" to "FiatLife worked this out."
)

/** One transaction: its category, a rule for its merchant, its parts, and the bill it paid. Mirrors web `TransactionPanel.tsx`. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SortingSheet(txn: Txn, state: TransactionsState, viewModel: TransactionsViewModel) {
    ModalBottomSheet(onDismissRequest = { viewModel.open(null) }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        SortingPanel(
            txn, state,
            onCategory = { category, always -> viewModel.categorize(txn, category, always) },
            onLeaveOut = { viewModel.leaveOut(txn) },
            onSplit = { viewModel.split(txn, it) },
            onJoin = { viewModel.joinAgain(txn) },
            onBill = { viewModel.setBill(txn, it) },
            onPrice = { viewModel.setPrice(txn, it) },
            targets = viewModel::targets,
            onLink = { role, ref, always -> viewModel.link(txn, role, ref, always) }
        )
    }
}

@Composable
internal fun SortingPanel(
    txn: Txn,
    state: TransactionsState,
    onCategory: (String, Boolean) -> Unit,
    onLeaveOut: () -> Unit,
    onSplit: (List<TxnPart>) -> Unit,
    onJoin: () -> Unit,
    onBill: (String?) -> Unit,
    onPrice: (Boolean) -> Unit = {},
    targets: suspend (LinkRole, String) -> LinkTargets? = { _, _ -> null },
    onLink: (LinkRole, String?, Boolean) -> Unit = { _, _, _ -> }
) {
    // Starts over for the next transaction, and when this one comes back changed.
    var parts by remember(txn) { mutableStateOf(txn.splits?.map { DraftPart(it.category, "%.2f".format(Locale.US, it.amount)) }) }
    val groups = remember(state.people) { categoryGroups(state.people) }

    Column(
        modifier = Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(start = 24.dp, end = 24.dp, bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp)
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).padding(end = 12.dp)) {
                Text(txn.name, style = MaterialTheme.typography.titleLarge)
                val day = runCatching { LocalDate.parse(txn.date).format(DATE) }.getOrDefault(txn.date)
                Quiet("$day, ${txn.accountName}" + if (txn.pending) ", pending" else "")
                if (txn.description.isNotBlank() && txn.description != txn.name) Quiet(txn.description)
            }
            Text(signed(txn.amount), style = MaterialTheme.typography.titleLarge)
        }

        BillQuestion(txn, state, onBill, onPrice)

        when (val p = parts) {
            null -> Sorting(txn, groups, state.busy, onCategory, onLeaveOut, onStartSplit = { category -> parts = listOf(DraftPart(category), DraftPart()) })
            else -> Splitting(txn, p, groups, state.busy, onChange = { parts = it }, onSave = onSplit, onStop = { if (txn.splits != null) onJoin() else parts = null })
        }
        LinkSection(txn, state, targets, onLink)
        state.problem?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }
    }
}

/** The bill a charge paid, or may have: yes, no, another one, and its new price. Mirrors web `BillQuestion.tsx`. */
@Composable
private fun BillQuestion(txn: Txn, state: TransactionsState, onBill: (String?) -> Unit, onPrice: (Boolean) -> Unit) {
    var picking by remember(txn) { mutableStateOf(false) }
    val suggested = txn.suggestedBillId
    if (txn.billId != null) {
        val name = state.bills[txn.billId]
        Row(verticalAlignment = Alignment.CenterVertically) {
            val paid = when {
                txn.billAuto -> name?.let { "Marked your $it bill paid automatically." } ?: "Marked a bill paid automatically."
                else -> (name?.let { "Paid your $it bill." } ?: "Paid a bill.") + if (txn.marksNext) " The next charges like this will mark it paid automatically." else ""
            }
            Text(paid, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
            TextButton(onClick = { onBill(null) }, enabled = !state.busy) { Text(if (txn.billAuto) "Undo" else "It didn't") }
        }
        txn.oldPrice?.let { old ->
            val now = Math.abs(txn.amount).formatCurrency()
            Notice("This was $now, but the bill says ${old.formatCurrency()}. Is $now the new price?") {
                Button(onClick = { onPrice(true) }, enabled = !state.busy) { Text("Update the bill") }
                Quieter("Keep ${old.formatCurrency()}", !state.busy) { onPrice(false) }
            }
        }
    } else if (suggested != null) {
        val several = txn.otherBills.isNotEmpty()
        val asked = when {
            several -> "This could be the payment of more than one bill. Which did it pay?"
            txn.atAnotherPrice -> "This looks like your ${txn.suggestedBillName} payment, but that bill is ${txn.suggestedBillAmount?.formatCurrency()}."
            else -> "This looks like your ${txn.suggestedBillName} payment."
        }
        Notice(asked) {
            if (several) {
                (listOf(BillName(suggested, txn.suggestedBillName.orEmpty())) + txn.otherBills).forEach { b ->
                    Button(onClick = { onBill(b.id) }, enabled = !state.busy) { Text(b.name) }
                }
            } else {
                Button(onClick = { onBill(suggested) }, enabled = !state.busy) { Text("Mark the bill paid") }
            }
            Quieter(if (several) "None of these" else "It isn't", !state.busy) { onBill(null) }
            Quieter("Another bill", !state.busy) { picking = true }
        }
    } else if (txn.canPayBill && state.payable.isNotEmpty()) {
        TextButton(onClick = { picking = true }, enabled = !state.busy) { Text("It paid a bill") }
    }
    if (picking) {
        AlertDialog(
            onDismissRequest = { picking = false },
            title = { Text("Which bill did it pay?") },
            text = {
                LazyColumn {
                    items(state.payable, key = { it.id }) { b ->
                        Text(
                            b.name,
                            style = MaterialTheme.typography.bodyLarge,
                            modifier = Modifier.fillMaxWidth().clickable { picking = false; onBill(b.id) }.padding(vertical = 14.dp)
                        )
                    }
                }
            },
            confirmButton = { TextButton(onClick = { picking = false }) { Text("Cancel") } }
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Notice(text: String, actions: @Composable () -> Unit) =
    Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.tertiaryContainer, contentColor = MaterialTheme.colorScheme.onTertiaryContainer, modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(text, style = MaterialTheme.typography.bodyLarge)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) { actions() }
        }
    }

@Composable
private fun Quieter(text: String, enabled: Boolean, onClick: () -> Unit) =
    TextButton(onClick = onClick, enabled = enabled) { Text(text, color = MaterialTheme.colorScheme.onTertiaryContainer) }

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ColumnScope.Sorting(
    txn: Txn,
    groups: List<CategoryGroup>,
    busy: Boolean,
    onCategory: (String, Boolean) -> Unit,
    onLeaveOut: () -> Unit,
    onStartSplit: (String) -> Unit
) {
    var category by remember(txn) { mutableStateOf(txn.category?.takeIf { it != SPLIT_CATEGORY }.orEmpty()) }
    var always by remember(txn) { mutableStateOf(txn.category == null && txn.merchant.isNotBlank() && !coversManyPayees(txn.merchant)) }
    // Money in is rarely everyday spending, and a chosen category has to be in sight.
    var more by remember(txn) { mutableStateOf(txn.amount > 0 || (category.isNotEmpty() && groups.first().items.none { it.first == category })) }

    groups.take(if (more) groups.size else 1).forEach { group ->
        Column {
            if (more) Quiet(group.label)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                group.items.forEach { (key, label) ->
                    FilterChip(
                        selected = category == key,
                        onClick = { category = key },
                        label = { Text(label, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.padding(vertical = 8.dp)) },
                        modifier = Modifier.heightIn(min = 44.dp)
                    )
                }
                if (!more) TextButton(onClick = { more = true }) { Text("More") }
            }
        }
    }
    txn.source?.let { SAYS[it] }?.let { Quiet(it) }

    if (txn.merchant.isNotBlank()) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Always use this for “${txn.merchant}”", style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f).padding(end = 12.dp))
            Switch(checked = always, onCheckedChange = { always = it })
        }
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button(onClick = { onCategory(category, always) }, enabled = !busy && category.isNotEmpty()) { Text(if (busy) "Saving…" else "Save and next") }
        OutlinedButton(onClick = { onStartSplit(category) }, enabled = !busy) { Text("Split") }
        if (txn.category != HIDDEN_CATEGORY) OutlinedButton(onClick = onLeaveOut, enabled = !busy) { Text("Leave out") }
    }
}

private data class DraftPart(val category: String = "", val amount: String = "")

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ColumnScope.Splitting(
    txn: Txn,
    parts: List<DraftPart>,
    groups: List<CategoryGroup>,
    busy: Boolean,
    onChange: (List<DraftPart>) -> Unit,
    onSave: (List<TxnPart>) -> Unit,
    onStop: () -> Unit
) {
    val options = remember(groups) { groups.flatMap { it.items } }
    val amounts = parts.map { it.amount.toDoubleOrNull() }
    val left = centsLeft(txn.amount, amounts)

    parts.forEachIndexed { i, part ->
        fun change(to: DraftPart) = onChange(parts.mapIndexed { k, p -> if (k == i) to else p })
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Choice("Category", options, part.category, { change(part.copy(category = it)) }, Modifier.weight(1f))
            CurrencyTextField(value = part.amount, onValueChange = { change(part.copy(amount = it)) }, label = "Amount", modifier = Modifier.width(128.dp))
        }
    }
    Text(
        when {
            left == 0L -> "The parts add up."
            left > 0 -> "${(left / 100.0).formatCurrency()} still to place."
            else -> "${(-left / 100.0).formatCurrency()} too much."
        },
        style = MaterialTheme.typography.bodyMedium,
        color = if (left == 0L) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error
    )
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button(
            onClick = { onSave(parts.map { TxnPart(it.category, it.amount.toDouble()) }) },
            enabled = !busy && left == 0L && parts.all { it.category.isNotEmpty() } && amounts.all { (it ?: 0.0) >= 0.005 }
        ) { Text(if (busy) "Saving…" else "Save parts") }
        OutlinedButton(onClick = { onChange(parts + DraftPart(amount = if (left > 0) "%.2f".format(Locale.US, left / 100.0) else "")) }, enabled = !busy) { Text("Add a part") }
        TextButton(onClick = onStop, enabled = !busy) { Text("Don't split") }
    }
}

@Composable
internal fun Quiet(text: String) = Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
