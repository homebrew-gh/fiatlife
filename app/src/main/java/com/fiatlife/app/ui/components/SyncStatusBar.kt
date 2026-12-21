package com.fiatlife.app.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

/** A strip for what the person should know: changes that need a choice, or a server that can't be reached. */
@Composable
fun SyncStatusBar(waiting: Int, stuck: Int, problem: String?, onReview: () -> Unit, modifier: Modifier = Modifier) {
    if (stuck == 0 && problem == null) return
    fun changes(n: Int) = "$n change${if (n == 1) "" else "s"}"
    val colors = MaterialTheme.colorScheme
    val text = if (stuck > 0) "${changes(stuck)} need${if (stuck == 1) "s" else ""} you to choose"
    else problem + if (waiting > 0) " ${changes(waiting)} will be sent later." else ""
    Row(
        modifier.fillMaxWidth().background(if (stuck > 0) colors.errorContainer else colors.surfaceVariant).padding(horizontal = 16.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(text, Modifier.weight(1f), color = if (stuck > 0) colors.onErrorContainer else colors.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
        if (stuck > 0) TextButton(onClick = onReview) { Text("Review") }
    }
}
