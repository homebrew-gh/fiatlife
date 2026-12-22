package com.fiatlife.app.ui.screens.settings

import android.Manifest
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.fiatlife.app.data.notification.NotifDetailLevel
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.input.KeyboardType
import com.fiatlife.app.domain.model.BankAccount
import com.fiatlife.app.domain.model.BankAccountType
import com.fiatlife.app.ui.components.MoneyText
import com.fiatlife.app.ui.components.SectionCard
import com.fiatlife.app.ui.components.formatBalanceAsOf
import com.fiatlife.app.ui.components.formatCurrency
import com.fiatlife.app.ui.screens.pin.SetPinSheet
import com.fiatlife.app.ui.theme.ProfitGreen
import com.fiatlife.app.ui.viewmodel.ServerCard
import com.fiatlife.app.ui.viewmodel.SettingsState
import com.fiatlife.app.ui.viewmodel.SettingsViewModel
import com.fiatlife.app.BuildConfig
import com.fiatlife.app.data.server.RecordTypes
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.foundation.clickable

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(
    viewModel: SettingsViewModel = hiltViewModel()
) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val server by viewModel.server.collectAsStateWithLifecycle()
    var showLogoutConfirmation by remember { mutableStateOf(false) }
    var showSetPinSheet by remember { mutableStateOf(false) }

    val context = LocalContext.current
    var hasNotifPermission by remember {
        mutableStateOf(
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                ContextCompat.checkSelfPermission(
                    context, Manifest.permission.POST_NOTIFICATIONS
                ) == android.content.pm.PackageManager.PERMISSION_GRANTED
            } else true
        )
    }

    val permissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        hasNotifPermission = granted
        if (granted) viewModel.setBillNotifEnabled(true)
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp)
    ) {
        item { ServerSection(server, state, viewModel) }
        if (server.account.members.size > 1) item { SharingSection(server, state, viewModel) }

        // App PIN Lock
        item {
            SectionCard(
                title = "App Lock",
                icon = Icons.Filled.Lock
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "PIN Lock",
                            style = MaterialTheme.typography.bodyLarge,
                            fontWeight = FontWeight.Medium
                        )
                        Text(
                            text = "Require PIN when returning to app",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    Switch(
                        checked = state.isPinLockEnabled,
                        onCheckedChange = { enabled ->
                            if (enabled && !state.hasPinSet) {
                                showSetPinSheet = true
                            } else {
                                viewModel.setPinLockEnabled(enabled)
                            }
                        }
                    )
                }

                if (state.hasPinSet) {
                    Spacer(modifier = Modifier.height(8.dp))
                    OutlinedButton(
                        onClick = { showSetPinSheet = true },
                        modifier = Modifier.fillMaxWidth(),
                        shape = MaterialTheme.shapes.medium
                    ) {
                        Icon(
                            Icons.Filled.Edit,
                            contentDescription = null,
                            modifier = Modifier.size(18.dp)
                        )
                        Spacer(modifier = Modifier.width(8.dp))
                        Text("Change PIN")
                    }
                }
            }
        }

        // Bill Notifications
        item {
            SectionCard(
                title = "Bill Reminders",
                icon = Icons.Filled.Notifications
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "Due Date Reminders",
                            style = MaterialTheme.typography.bodyLarge,
                            fontWeight = FontWeight.Medium
                        )
                        Text(
                            text = "Get notified before bills are due",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    Switch(
                        checked = state.billNotifEnabled,
                        onCheckedChange = { enabled ->
                            if (enabled && !hasNotifPermission && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                                com.fiatlife.app.data.security.BackSoon.expect(android.os.SystemClock.elapsedRealtime())
                                permissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                            } else {
                                viewModel.setBillNotifEnabled(enabled)
                            }
                        }
                    )
                }

                if (state.billNotifEnabled) {
                    Spacer(modifier = Modifier.height(16.dp))
                    HorizontalDivider()
                    Spacer(modifier = Modifier.height(12.dp))

                    Text(
                        text = "Notification Detail",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    Spacer(modifier = Modifier.height(8.dp))

                    SingleChoiceSegmentedButtonRow(modifier = Modifier.fillMaxWidth()) {
                        SegmentedButton(
                            selected = state.billNotifDetailLevel == NotifDetailLevel.PRIVATE,
                            onClick = { viewModel.setBillNotifDetailLevel(NotifDetailLevel.PRIVATE) },
                            shape = SegmentedButtonDefaults.itemShape(index = 0, count = 2)
                        ) {
                            Text("Private")
                        }
                        SegmentedButton(
                            selected = state.billNotifDetailLevel == NotifDetailLevel.DETAILED,
                            onClick = { viewModel.setBillNotifDetailLevel(NotifDetailLevel.DETAILED) },
                            shape = SegmentedButtonDefaults.itemShape(index = 1, count = 2)
                        ) {
                            Text("Detailed")
                        }
                    }

                    Spacer(modifier = Modifier.height(4.dp))
                    Text(
                        text = if (state.billNotifDetailLevel == NotifDetailLevel.PRIVATE)
                            "Shows generic reminder — no bill name or amount"
                        else
                            "Shows bill name, amount, and category",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )

                    Spacer(modifier = Modifier.height(16.dp))

                    Text(
                        text = "Remind Me",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    Spacer(modifier = Modifier.height(8.dp))

                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        listOf(1, 3, 7).forEach { days ->
                            val labelText = if (days == 1) "1 day" else "$days days"
                            FilterChip(
                                selected = state.billNotifReminderDays.contains(days),
                                onClick = { viewModel.toggleBillNotifReminderDay(days) },
                                label = { Text(labelText) }
                            )
                        }
                    }
                    Spacer(modifier = Modifier.height(4.dp))
                    Text(
                        text = "Send a reminder on each selected day before due date (you can pick more than one)",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            }
        }

        // Payment accounts (banks)
        item {
            SectionCard(
                title = "Accounts",
                icon = Icons.Filled.AccountBalance
            ) {
                Text(
                    text = "Checking, savings, retirement, and investment accounts. Checking and savings can be a bill's pay-from account. Connect SimpleFIN in the web app to sync balances.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                Spacer(modifier = Modifier.height(8.dp))
                state.bankAccounts.forEach { account ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable { viewModel.showEditBankAccount(account) }
                            .padding(vertical = 4.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = account.name,
                                style = MaterialTheme.typography.bodyMedium
                            )
                            Text(
                                text = account.accountType.displayName +
                                    if (account.simplefinAccountKey != null) " · Synced" else "",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                        account.balance?.let { balance ->
                            MoneyText(
                                amount = balance,
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurface
                            )
                        }
                        Icon(
                            Icons.Filled.ChevronRight,
                            contentDescription = "Edit",
                            modifier = Modifier.size(20.dp),
                            tint = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
                Spacer(modifier = Modifier.height(8.dp))
                OutlinedButton(
                    onClick = { viewModel.showAddBankAccount() },
                    modifier = Modifier.fillMaxWidth(),
                    shape = MaterialTheme.shapes.medium
                ) {
                    Icon(Icons.Filled.Add, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(modifier = Modifier.width(8.dp))
                    Text("Add account")
                }
            }
        }

        // Logout
        item {
            OutlinedButton(
                onClick = { showLogoutConfirmation = true },
                modifier = Modifier
                    .fillMaxWidth()
                    .height(48.dp),
                shape = MaterialTheme.shapes.large,
                colors = ButtonDefaults.outlinedButtonColors(
                    contentColor = MaterialTheme.colorScheme.error
                )
            ) {
                Icon(Icons.Filled.Logout, contentDescription = null)
                Spacer(modifier = Modifier.width(8.dp))
                Text("Sign Out")
            }
        }

        // About
        item {
            SectionCard(
                title = "About",
                icon = Icons.Filled.Info
            ) {
                Text(
                    text = "FiatLife ${BuildConfig.VERSION_NAME}",
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium
                )
                Text(
                    text = "Your records and files are kept on your own server, with a copy on this phone.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
        }

        item { Spacer(modifier = Modifier.height(80.dp)) }
    }

    if (showLogoutConfirmation) {
        AlertDialog(
            onDismissRequest = { showLogoutConfirmation = false },
            title = { Text("Sign Out") },
            text = {
                Text(
                    if (server.unsent == 0) "This removes FiatLife's records from this phone. They stay on your server, and come back when you sign in."
                    else "${server.unsent} change${if (server.unsent == 1) " hasn't" else "s haven't"} reached your server yet. Signing out now loses ${if (server.unsent == 1) "it" else "them"}."
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        showLogoutConfirmation = false
                        viewModel.signOut()
                    },
                    colors = ButtonDefaults.textButtonColors(
                        contentColor = MaterialTheme.colorScheme.error
                    )
                ) {
                    Text("Sign Out")
                }
            },
            dismissButton = {
                TextButton(onClick = { showLogoutConfirmation = false }) {
                    Text("Cancel")
                }
            }
        )
    }

    state.editingBankAccount?.let { account ->
        var name by remember(account) { mutableStateOf(account.name) }
        var type by remember(account) { mutableStateOf(account.accountType) }
        var balanceText by remember(account) {
            mutableStateOf(account.balance?.let { "%.2f".format(it) } ?: "")
        }
        val isLinked = account.simplefinAccountKey != null
        val parsedBalance = balanceText.replace(",", "").replace("$", "").trim()
            .takeIf { it.isNotEmpty() }?.toDoubleOrNull()
        val balanceValid = balanceText.isBlank() || parsedBalance != null
        var showDeleteConfirm by remember { mutableStateOf(false) }
        AlertDialog(
            onDismissRequest = { viewModel.dismissBankAccountDialog() },
            title = { Text(if (account.id.isEmpty()) "Add account" else "Edit account") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = name,
                        onValueChange = { name = it },
                        label = { Text("Account name") },
                        modifier = Modifier.fillMaxWidth(),
                        singleLine = true,
                        shape = MaterialTheme.shapes.medium,
                        placeholder = { Text("e.g. Chase Checking") }
                    )
                    BankAccountType.entries.chunked(2).forEach { rowTypes ->
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            rowTypes.forEach { option ->
                                FilterChip(
                                    selected = type == option,
                                    onClick = { type = option },
                                    label = { Text(option.displayName) },
                                    modifier = Modifier.weight(1f)
                                )
                            }
                        }
                    }
                    if (isLinked) {
                        val asOf = formatBalanceAsOf(account.balanceAsOf)
                        Column {
                            Text(
                                text = "Balance ${account.balance?.formatCurrency() ?: "—"}",
                                style = MaterialTheme.typography.bodyMedium
                            )
                            Text(
                                text = "Synced from SimpleFIN in the web app" +
                                    if (asOf.isNotEmpty()) " · as of $asOf" else "",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                    } else {
                        OutlinedTextField(
                            value = balanceText,
                            onValueChange = { balanceText = it },
                            label = { Text("Balance (optional)") },
                            modifier = Modifier.fillMaxWidth(),
                            singleLine = true,
                            isError = !balanceValid,
                            shape = MaterialTheme.shapes.medium,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal)
                        )
                    }
                    if (account.id.isNotEmpty()) {
                        TextButton(
                            onClick = { showDeleteConfirm = true },
                            colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)
                        ) { Text("Delete account") }
                    }
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        val balanceChanged = !isLinked && parsedBalance != account.balance
                        viewModel.saveBankAccount(
                            account.copy(
                                name = name.trim(),
                                type = type.name,
                                balance = if (balanceChanged) parsedBalance else account.balance,
                                availableBalance = if (balanceChanged) null else account.availableBalance,
                                balanceAsOf = if (balanceChanged) {
                                    parsedBalance?.let { System.currentTimeMillis() }
                                } else account.balanceAsOf
                            )
                        )
                    },
                    enabled = name.isNotBlank() && balanceValid
                ) { Text("Save") }
            },
            dismissButton = {
                TextButton(onClick = { viewModel.dismissBankAccountDialog() }) { Text("Cancel") }
            }
        )
        if (showDeleteConfirm) {
            AlertDialog(
                onDismissRequest = { showDeleteConfirm = false },
                title = { Text("Delete ${account.name}?") },
                text = { Text("Bills tagged with this account will show no payment account.") },
                confirmButton = {
                    TextButton(
                        onClick = {
                            viewModel.deleteBankAccount(account)
                            showDeleteConfirm = false
                        },
                        colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)
                    ) { Text("Delete") }
                },
                dismissButton = {
                    TextButton(onClick = { showDeleteConfirm = false }) { Text("Cancel") }
                }
            )
        }
    }

    if (showSetPinSheet) {
        ModalBottomSheet(
            onDismissRequest = { showSetPinSheet = false }
        ) {
            SetPinSheet(
                onSetPin = { pin ->
                    val ok = viewModel.pinPrefs.setPin(pin)
                    if (ok) viewModel.onPinSet()
                    ok
                },
                onDismiss = { showSetPinSheet = false }
            )
        }
    }
}

/** The server, the way to it, and who is in the household. */
@Composable
private fun ServerSection(server: ServerCard, state: SettingsState, viewModel: SettingsViewModel) {
    val links = LocalUriHandler.current
    val account = server.account
    var typing by rememberSaveable { mutableStateOf<String?>(null) }
    SectionCard(title = account.household?.title?.ifBlank { null } ?: "Your server", icon = Icons.Filled.Cloud) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Icon(
                    if (server.sync.reached) Icons.Filled.CloudDone else Icons.Filled.CloudOff,
                    contentDescription = null,
                    tint = if (server.sync.reached) ProfitGreen else MaterialTheme.colorScheme.error
                )
                Column(Modifier.weight(1f)) {
                    Text(server.sync.problem ?: if (server.sync.reached) "Connected" else "Connecting…", style = MaterialTheme.typography.titleSmall)
                    Text(account.address, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (server.unsent > 0) Text("${server.unsent} change${if (server.unsent == 1) "" else "s"} not sent yet", style = MaterialTheme.typography.bodySmall)
                }
                TextButton(onClick = viewModel::sync, enabled = !server.sync.busy) { Text("Sync") }
            }
            HorizontalDivider()
            account.members.sortedByDescending { it.user_id == account.userId }.forEach { m ->
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    Text(m.display_name.ifBlank { m.username } + if (m.user_id == account.userId) " (you)" else "", style = MaterialTheme.typography.bodyMedium)
                    Text(m.role, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            Text("Inviting someone, importing, and connecting SimpleFIN or CypherLog are in the web app.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { links.openUri(account.address) }, modifier = Modifier.weight(1f)) { Text("Open web app") }
                OutlinedButton(onClick = { typing = account.address }, modifier = Modifier.weight(1f)) { Text("Change address") }
            }
        }
    }
    typing?.let { address ->
        val close = { typing = null; viewModel.clearAddressProblem() }
        AlertDialog(
            onDismissRequest = close,
            title = { Text("Server address") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Use another address of the same server, such as its IP address or one that works over your VPN.")
                    OutlinedTextField(address, { typing = it }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri), modifier = Modifier.fillMaxWidth())
                    state.addressProblem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                }
            },
            confirmButton = { TextButton(onClick = { viewModel.changeAddress(address, close) }, enabled = !state.busy && address.isNotBlank()) { Text("Use") } },
            dismissButton = { TextButton(onClick = close) { Text("Cancel") } }
        )
    }
}

private val SHARED = with(RecordTypes) {
    listOf(
        "Bank accounts" to listOf(BANK_ACCOUNT), "Cards and loans" to listOf(CREDIT_ACCOUNT), "Bitcoin and cash" to listOf(BTC_WALLET, CASH_HOLDING),
        "Goals" to listOf(GOAL), "Paycheck" to listOf(PAYCHECK_SETTINGS)
    )
}

/** What the rest of the household sees of the person's own records. Mirrors the web app's Settings. */
@Composable
private fun SharingSection(server: ServerCard, state: SettingsState, viewModel: SettingsViewModel) = SectionCard(title = "Sharing", icon = Icons.Filled.Group) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(
            "Share all of your own records of a kind, or make them private. The combined view only counts what is shared. Bills and the budget are always shared.",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        SHARED.forEach { (label, types) ->
            Column {
                Text(label, style = MaterialTheme.typography.bodyMedium)
                Row {
                    TextButton(onClick = { viewModel.share(label, types, true) }, enabled = !state.busy) { Text("Share all") }
                    TextButton(onClick = { viewModel.share(label, types, false) }, enabled = !state.busy) { Text("Make private") }
                }
            }
        }
        if (state.statusMessage.isNotEmpty()) Text(state.statusMessage, style = MaterialTheme.typography.bodyMedium)
        if (server.joint.isNotEmpty()) {
            HorizontalDivider()
            Text("Joint accounts", style = MaterialTheme.typography.titleSmall)
            Text(
                "A joint account counts in the combined view, and in neither person's own.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            server.joint.forEach { row ->
                Row(Modifier.fillMaxWidth().clickable { viewModel.setJoint(row.key, !row.joint) }, verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(checked = row.joint, onCheckedChange = { viewModel.setJoint(row.key, it) })
                    Text(row.name, style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
    }
}
