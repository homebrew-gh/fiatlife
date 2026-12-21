package com.fiatlife.app.ui.components

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.fiatlife.app.data.server.Person
import com.fiatlife.app.domain.model.Bill

/** Combined, or one person's figures. Nothing to choose when there is only one person. */
@Composable
fun PersonSwitch(people: List<Person>, person: String?, me: String, onShow: (String?) -> Unit, modifier: Modifier = Modifier) {
    if (people.size < 2) return
    Row(modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        FilterChip(selected = person == null, onClick = { onShow(null) }, label = { Text("Combined") })
        people.forEach { p ->
            FilterChip(selected = person == p.id, onClick = { onShow(p.id) }, label = { Text(if (p.id == me) "Mine" else p.name) })
        }
    }
}

/** One choice from a short list. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun <T> Choice(label: String, options: List<Pair<T, String>>, value: T, onChange: (T) -> Unit, modifier: Modifier = Modifier) {
    var open by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(expanded = open, onExpandedChange = { open = it }, modifier = modifier) {
        OutlinedTextField(
            value = options.firstOrNull { it.first == value }?.second.orEmpty(),
            onValueChange = {},
            readOnly = true,
            label = { Text(label) },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
            modifier = Modifier.fillMaxWidth().menuAnchor(),
            shape = MaterialTheme.shapes.medium
        )
        ExposedDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            options.forEach { (key, text) -> DropdownMenuItem(text = { Text(text) }, onClick = { open = false; onChange(key) }) }
        }
    }
}

/** What a bill's form holds about the household. Mirrors web `BillHousehold.tsx`. */
data class BillShare(val person: String? = null, val coverage: String = "none", val amount: String = "", val by: String = "") {
    constructor(bill: Bill?) : this(
        bill?.personUserId, bill?.coverage ?: "none", bill?.coveredAmount?.let { "%.2f".format(java.util.Locale.US, it) }.orEmpty(), bill?.coveredBy.orEmpty()
    )

    fun problem(full: Double): String? = when {
        coverage != "partial" -> null
        (amount.toDoubleOrNull() ?: 0.0) <= 0.0 -> "Enter the amount they pay."
        amount.toDouble() > full + 0.004 -> "That's more than the bill."
        else -> null
    }

    fun on(bill: Bill): Bill = bill.copy(
        personUserId = person,
        coverage = coverage,
        coveredAmount = if (coverage == "partial") amount.toDoubleOrNull() else null,
        coveredBy = if (coverage == "none") "" else by.trim()
    )
}

/** Whose bill it is, and whether someone else pays it: covered money stays out of the totals. */
@Composable
fun BillShareFields(value: BillShare, people: List<Person>, billAmount: Double, onChange: (BillShare) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (people.size > 1) {
            Choice("Whose bill", listOf<Pair<String?, String>>(null to "Not tagged") + people.map { it.id to it.name }, value.person, { onChange(value.copy(person = it)) })
            Hint("An untagged bill counts under whoever added it.")
        }
        Choice("Paid by someone else", listOf("none" to "No", "full" to "All of it", "partial" to "Part of it"), value.coverage, { onChange(value.copy(coverage = it)) })
        if (value.coverage == "partial") {
            CurrencyTextField(value = value.amount, onValueChange = { onChange(value.copy(amount = it)) }, label = "Amount they pay", modifier = Modifier.fillMaxWidth())
            value.problem(billAmount)?.let { Hint(it) }
        }
        if (value.coverage != "none") {
            OutlinedTextField(
                value = value.by,
                onValueChange = { onChange(value.copy(by = it)) },
                label = { Text("Who pays") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
                shape = MaterialTheme.shapes.medium
            )
            Hint("What they pay is left out of your totals. The bill stays in the list.")
        }
    }
}

@Composable
private fun Hint(text: String) = Text(text, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)

/** Whose a bill is, and what someone else pays, in a few words each. */
fun billShareNotes(bill: Bill, people: List<Person>): List<String> {
    val by = bill.coveredBy.ifBlank { "someone else" }
    return listOfNotNull(
        people.takeIf { it.size > 1 }?.firstOrNull { it.id == bill.personUserId }?.name,
        when (bill.coverage) {
            "full" -> "Paid by $by"
            "partial" -> "${(bill.coveredAmount ?: 0.0).formatCurrency()} paid by $by"
            else -> null
        }
    )
}

@Composable
fun NoteBadge(text: String) = Surface(shape = MaterialTheme.shapes.small, color = MaterialTheme.colorScheme.surfaceVariant) {
    Text(text, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp))
}
