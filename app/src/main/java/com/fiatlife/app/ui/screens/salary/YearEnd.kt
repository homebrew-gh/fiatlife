package com.fiatlife.app.ui.screens.salary

import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.EventAvailable
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.fiatlife.app.domain.model.SalaryConfig
import com.fiatlife.app.domain.model.SalarySummary
import com.fiatlife.app.domain.model.isClosed
import com.fiatlife.app.ui.components.SectionCard

private fun paydays(n: Int) = if (n == 1) "1 payday isn't logged yet." else "$n paydays aren't logged yet."

/** From January 1, until last year is closed. */
@Composable
internal fun FinishYearCard(year: Int, config: SalaryConfig, onOpen: () -> Unit) {
    val missing = SalarySummary.missingPaydaysForYear(config, year).size
    SectionCard(title = "Finish $year", icon = Icons.Filled.EventAvailable, action = { TextButton(onClick = onOpen) { Text("Open") } }) {
        Note(if (missing > 0) paydays(missing) else "Every payday is logged. Close the year when you're ready.")
    }
}

/** Closing a past year, or opening it again. The W-2 and the tax return are in the web app. */
@Composable
internal fun YearEndCard(year: Int, config: SalaryConfig, onClose: (Int) -> Unit, onReopen: (Int) -> Unit) {
    var asking by rememberSaveable(year) { mutableStateOf(false) }
    if (config.isClosed(year)) {
        SectionCard(title = "$year is closed", icon = Icons.Filled.Lock) {
            Note("Its paychecks can't be changed unless you reopen it.")
            Spacer(Modifier.height(12.dp))
            OutlinedButton(onClick = { onReopen(year) }) { Text("Reopen $year") }
        }
        return
    }
    val missing = SalarySummary.missingPaydaysForYear(config, year).size
    SectionCard(title = "Finish $year", icon = Icons.Filled.EventAvailable) {
        Note(
            if (missing > 0) "${paydays(missing)} Log ${if (missing == 1) "it" else "them"} below, then close the year."
            else "Every payday is logged. Closing the year keeps its paychecks as they are."
        )
        Spacer(Modifier.height(4.dp))
        Note("You can match your W-2 and add your tax return in the web app.")
        Spacer(Modifier.height(12.dp))
        Button(onClick = { asking = true }, enabled = missing == 0) { Text("Close $year") }
    }
    if (asking) {
        AlertDialog(
            onDismissRequest = { asking = false },
            title = { Text("Close $year?") },
            text = { Text("Its paychecks can't be changed unless you reopen it.") },
            confirmButton = { TextButton(onClick = { asking = false; onClose(year) }) { Text("Close $year") } },
            dismissButton = { TextButton(onClick = { asking = false }) { Text("Cancel") } }
        )
    }
}

@Composable
private fun Note(text: String) =
    Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
