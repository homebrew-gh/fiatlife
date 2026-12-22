package com.fiatlife.app.ui.screens.spending

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import com.fiatlife.app.domain.model.LinkRole
import com.fiatlife.app.domain.model.LinkTarget
import com.fiatlife.app.domain.model.LinkTargets
import com.fiatlife.app.domain.model.Txn
import com.fiatlife.app.ui.viewmodel.TransactionsState
import kotlinx.coroutines.delay

private val LinkRole.label get() = if (this == LinkRole.BUSINESS) "Business" else "Project"

/** The home record a payment belongs to, in CypherLog. Mirrors web `LinkSection.tsx`. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun LinkSection(txn: Txn, state: TransactionsState, targets: suspend (LinkRole, String) -> LinkTargets?, onLink: (LinkRole, String?, Boolean) -> Unit) {
    val offer = state.cypherLog && txn.canLink
    val rows = LinkRole.entries.filter { offer || txn.link(it) != null }
    if (rows.isEmpty()) return
    // Closes when the link has been saved, which brings the transaction back changed.
    var picking by remember(txn) { mutableStateOf<LinkRole?>(null) }
    val links = LocalUriHandler.current

    HorizontalDivider()
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("In CypherLog", style = MaterialTheme.typography.titleSmall)
        rows.forEach { role ->
            val link = txn.link(role)
            Column {
                Quiet(role.label)
                if (link != null) {
                    Text(link.name ?: "Its name isn't available", style = MaterialTheme.typography.bodyLarge)
                    if (link.automatic) Quiet("Linked automatically")
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (offer && picking != role) {
                        TextButton(onClick = { picking = role }, enabled = !state.busy) { Text(if (link != null) "Change" else "Link a ${role.key}") }
                    }
                    if (link != null) {
                        TextButton(onClick = { onLink(role, null, false) }, enabled = !state.busy) { Text("Remove") }
                        link.url?.let { url -> TextButton(onClick = { runCatching { links.openUri(url) } }) { Text("Open") } }
                    }
                }
                if (picking == role) Picker(txn, role, state.busy, targets, onPick = { ref, always -> onLink(role, ref, always) }, onClose = { picking = null })
            }
        }
    }
}

@Composable
private fun Picker(txn: Txn, role: LinkRole, busy: Boolean, targets: suspend (LinkRole, String) -> LinkTargets?, onPick: (String, Boolean) -> Unit, onClose: () -> Unit) {
    var text by remember { mutableStateOf("") }
    var got by remember { mutableStateOf<LinkTargets?>(null) }
    var loading by remember { mutableStateOf(true) }
    var chosen by remember { mutableStateOf<LinkTarget?>(null) }
    var always by remember { mutableStateOf(false) }
    LaunchedEffect(role, text) {
        if (text.isNotEmpty()) delay(200)
        got = targets(role, text)
        loading = false
    }
    val list = got?.list.orEmpty()

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(value = text, onValueChange = { text = it }, label = { Text("Find a ${role.key}") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        when {
            loading -> Quiet("Loading…")
            got == null -> Quiet("Your server can't be reached, so nothing can be linked right now.")
            got?.status == "not_connected" -> Quiet("CypherLog isn't connected. Connect it in the web app, under Settings.")
            got?.status == "refused" -> Quiet("CypherLog no longer accepts the key. Connect it again in the web app, under Settings.")
            got?.status != "ok" -> Quiet("CypherLog isn't answering right now.")
            list.isEmpty() -> Quiet(if (text.isNotBlank()) "Nothing by that name." else "CypherLog has no ${if (role == LinkRole.BUSINESS) "businesses" else "projects"} yet. Add one there first.")
        }
        // The sheet itself scrolls. A long list is narrowed by name.
        list.take(SHOWN).forEach { t ->
            // Everyone who sees this account would see the link.
            val hidden = txn.accountShared && !t.shared
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).selectable(selected = chosen?.ref == t.ref, enabled = !hidden, role = Role.RadioButton) { chosen = t }
            ) {
                RadioButton(selected = chosen?.ref == t.ref, onClick = null, enabled = !hidden)
                Column(Modifier.padding(start = 12.dp)) {
                    Text(t.name, style = MaterialTheme.typography.bodyLarge)
                    (if (hidden) "Private in CypherLog, and this account is shared" else t.detail)?.let { Quiet(it) }
                }
            }
        }
        if (list.size > SHOWN) Quiet("${list.size - SHOWN} more. Type part of the name to find one.")
        if (role == LinkRole.BUSINESS && txn.merchant.isNotBlank() && list.isNotEmpty()) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Always link “${txn.merchant}” payments to this business, past ones too", style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f).padding(end = 12.dp))
                Switch(checked = always, onCheckedChange = { always = it })
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { chosen?.let { onPick(it.ref, always) } }, enabled = !busy && chosen != null) { Text(if (busy) "Linking…" else "Link") }
            TextButton(onClick = onClose, enabled = !busy) { Text("Cancel") }
        }
    }
}

private const val SHOWN = 8
