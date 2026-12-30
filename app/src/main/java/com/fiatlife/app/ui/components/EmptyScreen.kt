package com.fiatlife.app.ui.components

import androidx.compose.foundation.layout.Column
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CloudOff
import androidx.compose.material.icons.filled.FilterAltOff
import androidx.compose.material.icons.filled.Sync
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.graphics.vector.ImageVector

/** What an empty screen has to know before it says there is nothing. */
data class RecordsHere(
    /** The server has answered once, so what's missing here is missing there too. */
    val arrived: Boolean = true,
    val problem: String? = null,
    /** The one person whose records are shown, when that is what leaves the rest out. */
    val only: String? = null,
    val showEveryone: () -> Unit = {}
)

val LocalRecordsHere = staticCompositionLocalOf { RecordsHere() }

/** A screen with nothing on it says what belongs there, and has the one button that adds it. */
@Composable
fun EmptyScreen(icon: ImageVector, title: String, text: String, button: String, onClick: () -> Unit, other: (@Composable () -> Unit)? = null) {
    val records = LocalRecordsHere.current
    when {
        // Before the first answer, "nothing yet" would look like lost records.
        !records.arrived && records.problem != null -> EmptyState(Icons.Filled.CloudOff, "Your records aren't on this phone yet", "They come from your server when it can be reached.")
        !records.arrived -> EmptyState(Icons.Filled.Sync, "Getting your records", "They come from your server.")
        records.only != null -> EmptyState(Icons.Filled.FilterAltOff, "Nothing here for ${records.only}", "You're looking at one person's records.") {
            Button(onClick = records.showEveryone) { Text("Show everyone's") }
        }
        else -> EmptyState(icon, title, text) {
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Button(onClick = onClick) { Text(button) }
                other?.invoke()
            }
        }
    }
}
