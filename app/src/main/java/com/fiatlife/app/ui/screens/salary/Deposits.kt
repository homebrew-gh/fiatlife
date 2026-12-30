@file:OptIn(ExperimentalMaterial3Api::class)

package com.fiatlife.app.ui.screens.salary

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.AccountBalanceWallet
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.fiatlife.app.domain.model.*
import com.fiatlife.app.ui.components.*
import com.fiatlife.app.ui.theme.*
import java.util.UUID
import kotlin.math.roundToInt

private fun Place.described() = if (name.equals(goesTo.label, ignoreCase = true)) name else "$name (${goesTo.label.lowercase()})"

/** Choose one of [options], by its text. */
@Composable
internal fun <T> Picker(label: String, value: String, options: List<Pair<String, T>>, modifier: Modifier = Modifier, small: Boolean = false, onPick: (T) -> Unit) {
    var open by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(expanded = open, onExpandedChange = { open = it }, modifier = modifier) {
        OutlinedTextField(
            value = value, onValueChange = {}, readOnly = true, singleLine = true, label = { Text(label) },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
            textStyle = if (small) MaterialTheme.typography.bodySmall else LocalTextStyle.current,
            modifier = Modifier.fillMaxWidth().menuAnchor(), shape = if (small) MaterialTheme.shapes.small else MaterialTheme.shapes.medium
        )
        ExposedDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            options.forEach { (text, it) -> DropdownMenuItem(text = { Text(text) }, onClick = { onPick(it); open = false }) }
        }
    }
}

/**
 * How a paycheck being logged is split. [usual] follows the pay setup until something is changed;
 * [rest] is the deposit that gets what the others leave.
 */
internal data class Split(val usual: Boolean = false, val list: List<PaycheckDeposit> = emptyList(), val rest: String? = null) {
    fun deposits(config: SalaryConfig, net: Double): List<PaycheckDeposit> = if (usual) usualDeposits(config.directDeposits, net) else takeRest(list, rest, net)

    companion object {
        fun of(entry: PaycheckLogEntry?, config: SalaryConfig): Split {
            // One logged before this was asked says nothing, rather than guess.
            if (entry == null || !entry.depositsRecorded) return Split(usual = entry == null)
            val rest = config.directDeposits.firstOrNull { it.isRemainder }?.id
            val list = entry.deposits.orEmpty()
            return Split(list = list, rest = rest.takeIf { r -> list.any { it.id == r } && unassigned(list, entry.netPay) == 0.0 })
        }
    }
}

/** Where one paycheck's net pay went. */
@Composable
internal fun DepositSplitSection(split: Split, config: SalaryConfig, places: List<Place>, net: Double, onChange: (Split) -> Unit) {
    val list = split.deposits(config, net)
    val rest = if (split.usual) config.directDeposits.firstOrNull { it.isRemainder }?.id else split.rest
    val left = if (list.isEmpty()) 0.0 else unassigned(list, net)
    val choices = (config.directDeposits.map { placeOf(it, places) } + list.map { placeOf(it, places) } + places).distinctBy { it.key }
    fun PaycheckDeposit.at(p: Place) = copy(accountName = p.name, goesTo = p.goesTo.name, accountId = p.id)

    Column {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text("Where it was deposited", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
            val next = choices.firstOrNull { c -> list.none { placeOf(it, places).key == c.key } }
            if (next != null) TextButton(onClick = {
                val amount = if (list.isEmpty()) net else left
                onChange(Split(list = list + PaycheckDeposit(id = UUID.randomUUID().toString(), amount = amount.coerceAtLeast(0.0)).at(next), rest = rest))
            }) { Text("+ Add") }
        }
        if (!split.usual && config.directDeposits.isNotEmpty()) TextButton(onClick = { onChange(Split(usual = true)) }, contentPadding = PaddingValues(0.dp)) { Text("Use your usual split") }
        if (list.isEmpty()) Note(if (config.directDeposits.isEmpty()) "Not recorded. Add your usual split once under Direct Deposits and it fills in here." else "Not recorded.")
        list.forEach { d ->
            fun change(to: PaycheckDeposit, keepRest: Boolean) = onChange(Split(list = list.map { if (it.id == d.id) to else it }, rest = rest.takeIf { keepRest || it != d.id }))
            Row(Modifier.fillMaxWidth().padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Picker("To", placeOf(d, places).name, choices.map { it.described() to it }, Modifier.weight(1f), small = true) { change(d.at(it), keepRest = true) }
                // Typed text stays as typed; otherwise the amount follows the others.
                var typed by remember(d.id) { mutableStateOf<String?>(null) }
                val shown = typed?.takeIf { (it.toDoubleOrNull() ?: 0.0) == d.amount } ?: "%.2f".format(java.util.Locale.US, d.amount)
                OutlinedTextField(
                    value = shown,
                    onValueChange = { t ->
                        if (t == shown) return@OutlinedTextField
                        if (Regex("\\d*\\.?\\d{0,2}").matches(t)) { typed = t; change(d.copy(amount = t.toDoubleOrNull() ?: 0.0), keepRest = false) }
                    },
                    label = { Text("$") }, modifier = Modifier.width(104.dp), singleLine = true, textStyle = MaterialTheme.typography.bodySmall,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), shape = MaterialTheme.shapes.small
                )
                IconButton(onClick = { onChange(Split(list = list.filter { it.id != d.id }, rest = rest.takeIf { it != d.id })) }, modifier = Modifier.size(32.dp)) {
                    Icon(Icons.Outlined.Delete, "Remove ${d.accountName}", modifier = Modifier.size(16.dp))
                }
            }
        }
        if (left > 0) Note("${left.formatCurrency()} of your take-home isn't in a deposit yet.")
        if (left < 0) Text("The deposits come to ${(-left).formatCurrency()} more than your take-home.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
    }
}

@Composable
private fun Note(text: String) = Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)

/** The year's take-home by where it was deposited. */
@Composable
internal fun WherePayWentCard(year: Int, logs: List<PaycheckLogEntry>, places: List<Place>, usual: Boolean, closed: Boolean, onFill: (Set<String>) -> Unit) {
    val totals = remember(logs, places) { depositTotals(logs, places) }
    val many = totals.unrecorded.size
    // Nothing to show and nothing to do: the Direct Deposits card below says how to start.
    if (totals.all <= 0 && (!usual || closed)) return
    SectionCard(title = "Where your pay went in $year", icon = Icons.Filled.AccountBalanceWallet) {
        if (totals.saved > 0) {
            MoneyText(amount = totals.saved, style = MaterialTheme.typography.headlineSmall)
            Note("sent straight to savings, investments and bitcoin, ${(totals.saved / totals.all * 100).roundToInt()}% of take-home")
            Spacer(Modifier.height(8.dp))
        }
        (totals.places.map { it.place.described() to it.amount } + listOf("Not in a deposit" to totals.unassigned).filter { it.second > 0 }).forEach { (name, amount) ->
            Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(name, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                MoneyText(amount = amount, style = MaterialTheme.typography.bodyLarge)
            }
        }
        if (many > 0) {
            Note(
                if (totals.all > 0) "${if (many == 1) "One paycheck doesn't" else "$many paychecks don't"} say where the money went, so ${if (many == 1) "it isn't" else "they aren't"} counted here."
                else "None of these paychecks say where the money went yet."
            )
            if (usual && !closed) TextButton(onClick = { onFill(totals.unrecorded.map { it.id }.toSet()) }, contentPadding = PaddingValues(0.dp)) {
                Text("Use your usual split for ${if (many == 1) "it" else "them"}")
            }
        }
    }
}

@Composable
internal fun DepositDialog(deposit: DirectDeposit?, places: List<Place>, onDismiss: () -> Unit, onSave: (DirectDeposit) -> Unit) {
    val before = deposit?.let { placeOf(it, places) }
    var account by remember { mutableStateOf(before?.takeIf { it.id != null }) }
    var name by remember { mutableStateOf(before?.takeIf { it.id == null }?.name.orEmpty()) }
    var kind by remember { mutableStateOf(before?.goesTo ?: GoesTo.CHECKING) }
    var amount by remember { mutableStateOf(deposit?.amount?.takeIf { it > 0 }?.toString() ?: "") }
    var isPercentage by remember { mutableStateOf(deposit?.isPercentage ?: false) }
    var isRemainder by remember { mutableStateOf(deposit?.isRemainder ?: false) }
    var bank by remember { mutableStateOf(deposit?.bankName.orEmpty()) }
    val elsewhere = "An account that isn't in FiatLife"

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(if (deposit == null) "Add Direct Deposit" else "Edit Direct Deposit") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (places.isNotEmpty()) Picker("Goes to", account?.described() ?: elsewhere, places.map { it.described() to it } + (elsewhere to null)) { account = it }
                if (account == null) {
                    OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text("Name, such as River") }, modifier = Modifier.fillMaxWidth(), singleLine = true, shape = MaterialTheme.shapes.medium)
                    Picker("What it is", kind.label, GoesTo.entries.map { it.label to it }) { kind = it }
                }
                OutlinedTextField(value = bank, onValueChange = { bank = it }, label = { Text("Bank name on your paystub (optional)") }, modifier = Modifier.fillMaxWidth(), singleLine = true, shape = MaterialTheme.shapes.medium)
                if ((account?.goesTo ?: kind).saved) Note("Counts as saved in your budget, and never as money in checking.")
                FilterChip(selected = isRemainder, onClick = { isRemainder = !isRemainder }, label = { Text("Remainder") })
                if (!isRemainder) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (isPercentage) PercentageTextField(value = amount, onValueChange = { amount = it }, label = "Amount", modifier = Modifier.weight(1f))
                        else CurrencyTextField(value = amount, onValueChange = { amount = it }, label = "Amount", modifier = Modifier.weight(1f))
                        FilterChip(selected = isPercentage, onClick = { isPercentage = !isPercentage }, label = { Text("%") })
                    }
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    onSave(
                        (deposit ?: DirectDeposit()).copy(
                            accountName = account?.name ?: name.trim(),
                            bankName = bank.trim(),
                            goesTo = (account?.goesTo ?: kind).name,
                            accountId = account?.id,
                            amount = if (isRemainder) 0.0 else amount.toDoubleOrNull() ?: 0.0,
                            isPercentage = isPercentage,
                            isRemainder = isRemainder
                        )
                    )
                },
                enabled = (account != null || name.isNotBlank()) && (isRemainder || (amount.toDoubleOrNull() ?: 0.0) > 0)
            ) { Text("Save") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } }
    )
}
