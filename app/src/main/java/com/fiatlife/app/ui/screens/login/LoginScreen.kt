package com.fiatlife.app.ui.screens.login

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.ActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.AttachMoney
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.fiatlife.app.ui.components.AppCard
import com.fiatlife.app.data.nostr.AmberSigner
import com.fiatlife.app.data.nostr.amberPubkeyToHex
import com.fiatlife.app.ui.viewmodel.SignInState
import com.fiatlife.app.ui.viewmodel.SignInViewModel

private const val TRUST_GUIDE = "https://docs.start9.com/start-os/trust-ca.html"

/** Everything before the app itself: the server's address, trusting its certificate, and who this is. */
@Composable
fun SignInScreen(viewModel: SignInViewModel = hiltViewModel()) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val account by viewModel.account.collectAsStateWithLifecycle()
    val waiting by viewModel.waiting.collectAsStateWithLifecycle(0)

    Surface(Modifier.fillMaxSize()) {
        Column(
            Modifier.fillMaxSize().systemBarsPadding().imePadding().verticalScroll(rememberScrollState()).padding(24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(16.dp)
        ) {
            Icon(Icons.Filled.AttachMoney, contentDescription = null, modifier = Modifier.size(56.dp), tint = MaterialTheme.colorScheme.primary)
            Text("FiatLife", style = MaterialTheme.typography.headlineLarge, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary)
            if (waiting > 0) Note("$waiting change${if (waiting == 1) "" else "s"} on this phone still need to reach your server. Sign in as the same person to send ${if (waiting == 1) "it" else "them"}.")
            when {
                account.signedIn -> NoHousehold(state, viewModel)
                state.askAddress -> AddressStep(state, account.address, viewModel::useAddress)
                state.ticket != null -> JoinStep(state, viewModel::join)
                else -> SignInStep(state, account.address, viewModel)
            }
        }
    }
}

@Composable
private fun AddressStep(state: SignInState, current: String, onUse: (String) -> Unit) {
    var address by rememberSaveable { mutableStateOf(current) }
    Lead("Where is your FiatLife server? In StartOS, open FiatLife and copy one of its Web UI addresses. Any of them works.")
    OutlinedTextField(
        value = address,
        onValueChange = { address = it },
        label = { Text("Server address") },
        placeholder = { Text("https://your-server.local:12345") },
        singleLine = true,
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
        modifier = Modifier.fillMaxWidth()
    )
    Outcome(state)
    if (state.untrusted) TrustSteps()
    Go(if (state.untrusted) "Try again" else "Continue", state, address.isNotBlank()) { onUse(address) }
}

/** Android 13 and later name the menus this way; older versions differ a little. */
@Composable
private fun TrustSteps() {
    val context = LocalContext.current
    val links = LocalUriHandler.current
    Card(Modifier.fillMaxWidth(), colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.secondaryContainer)) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Trust your server's certificate", style = MaterialTheme.typography.titleMedium)
            listOf(
                "Get your server's Root CA file onto this phone. Start9's guide shows where to download it.",
                "In this phone's Settings, open Security & privacy, then More security & privacy (or More security settings), then Encryption & credentials.",
                "Tap Install a certificate, then CA certificate, then Install anyway, and pick the file.",
                "Come back here and try again."
            ).forEachIndexed { i, step -> Text("${i + 1}. $step", style = MaterialTheme.typography.bodyMedium) }
            Text("Android will warn that the certificate's owner could watch your traffic. The owner here is your own server.", style = MaterialTheme.typography.bodySmall)
            OutlinedButton(onClick = { links.openUri(TRUST_GUIDE) }, modifier = Modifier.fillMaxWidth()) { Text("Open Start9's guide") }
            OutlinedButton(
                onClick = { runCatching { context.startActivity(Intent(Settings.ACTION_SECURITY_SETTINGS)) } },
                modifier = Modifier.fillMaxWidth()
            ) { Text("Open security settings") }
        }
    }
}

@Composable
private fun SignInStep(state: SignInState, address: String, viewModel: SignInViewModel) {
    val context = LocalContext.current
    val links = LocalUriHandler.current
    var link by remember { mutableStateOf("") }
    var username by rememberSaveable { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    val amber = rememberAmber(viewModel)

    Text(address, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    TextButton(onClick = viewModel::changeAddress, enabled = !state.busy) { Text("Change address") }
    Outcome(state)

    Section("With your Nostr key") {
        val installed = remember { context.packageManager.queryIntentActivities(signerIntent(), 0).isNotEmpty() }
        if (installed) Go("Sign in with Amber", state, true, amber)
        OutlinedTextField(
            value = link,
            onValueChange = { link = it },
            label = { Text(if (installed) "Or a signer link" else "Signer link") },
            placeholder = { Text("bunker://") },
            singleLine = true,
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
            modifier = Modifier.fillMaxWidth()
        )
        state.approve?.takeIf { it.startsWith("https://") }?.let { page ->
            Note("The signer wants you to approve this first.")
            OutlinedButton(onClick = { links.openUri(page) }, modifier = Modifier.fillMaxWidth()) { Text("Open its page") }
        }
        OutlinedButton(onClick = { viewModel.withLink(link) }, enabled = link.isNotBlank() && !state.busy, modifier = Modifier.fillMaxWidth()) { Text("Sign in with signer link") }
    }

    HorizontalDivider()
    Section("With a password") {
        val signIn = { if (username.isNotBlank() && password.isNotEmpty()) viewModel.withPassword(username, password) }
        OutlinedTextField(
            value = username,
            onValueChange = { username = it },
            label = { Text("Username") },
            singleLine = true,
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
            modifier = Modifier.fillMaxWidth()
        )
        OutlinedTextField(
            value = password,
            onValueChange = { password = it },
            label = { Text("Password") },
            singleLine = true,
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Go),
            keyboardActions = KeyboardActions(onGo = { signIn() }),
            modifier = Modifier.fillMaxWidth()
        )
        Go("Sign in", state, username.isNotBlank() && password.isNotEmpty(), signIn)
    }
}

private fun signerIntent() = Intent(Intent.ACTION_VIEW, Uri.parse("nostrsigner:"))

/** Asks Amber (NIP-55) who the person is, then has it sign the sign-in. The key stays in Amber. */
@Composable
private fun rememberAmber(viewModel: SignInViewModel): () -> Unit {
    val context = LocalContext.current
    var signer by remember { mutableStateOf<AmberSigner?>(null) }
    val sign = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { signer?.onSignResult(it) }
    val who = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val key = parseAmberResult(result).first
        val app = parseAmberResult(result).second ?: context.packageManager.queryIntentActivities(signerIntent(), 0).firstOrNull()?.activityInfo?.packageName
        if (key == null || app == null) viewModel.failed("Amber didn't share your public key. Try again and approve the request.")
        else {
            val amber = AmberSigner(context.applicationContext, amberPubkeyToHex(key), app).apply { setLaunchSign(sign::launch) }
            signer = amber
            viewModel.withSigner(amber)
        }
    }
    return {
        val ask = signerIntent().putExtra("type", "get_public_key").putExtra("permissions", """[{"type":"sign_event","kind":27235}]""")
        runCatching { who.launch(ask) }.onFailure { viewModel.failed("Amber couldn't be opened.") }
    }
}

/** The public key and app name in Amber's answer, or nulls. */
private fun parseAmberResult(result: ActivityResult): Pair<String?, String?> {
    val data = result.data?.takeIf { result.resultCode == Activity.RESULT_OK } ?: return null to null
    fun read(vararg names: String) = names.firstNotNullOfOrNull { n ->
        (runCatching { data.getStringExtra(n) }.getOrNull() ?: runCatching { data.data?.getQueryParameter(n) }.getOrNull())?.trim()?.takeIf { it.isNotEmpty() }
    }
    return read("result", "pubkey", "signature") to read("package", "signer_package")
}

@Composable
private fun JoinStep(state: SignInState, onJoin: (String, String) -> Unit) {
    var username by rememberSaveable { mutableStateOf("") }
    var name by rememberSaveable { mutableStateOf("") }
    Lead("You're invited. Choose how you'll appear in the household.")
    OutlinedTextField(
        value = username,
        onValueChange = { username = it },
        label = { Text("Username") },
        supportingText = { Text("Lower-case letters, numbers, dots, - and _") },
        singleLine = true,
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
        modifier = Modifier.fillMaxWidth()
    )
    OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text("Name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    Outcome(state)
    Go("Join", state, username.isNotBlank()) { onJoin(username, name) }
}

@Composable
private fun NoHousehold(state: SignInState, viewModel: SignInViewModel) {
    val links = LocalUriHandler.current
    val account by viewModel.account.collectAsStateWithLifecycle()
    Lead("You're signed in, but not in a household yet. Set one up in FiatLife's web app, or ask to be invited to one.")
    Outcome(state)
    OutlinedButton(onClick = { links.openUri(account.address) }, modifier = Modifier.fillMaxWidth()) { Text("Open the web app") }
    Go("Check again", state, true, viewModel::checkAgain)
    TextButton(onClick = viewModel::signOut, enabled = !state.busy) { Text("Sign out") }
}

@Composable
private fun Section(title: String, content: @Composable ColumnScope.() -> Unit) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(title, style = MaterialTheme.typography.titleMedium)
        content()
    }
}

@Composable
private fun Lead(text: String) = Text(text, style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center)

@Composable
private fun Note(text: String) = AppCard { Text(text, Modifier.padding(16.dp), style = MaterialTheme.typography.bodyMedium) }

@Composable
private fun Outcome(state: SignInState) {
    if (state.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    state.problem?.let {
        Card(Modifier.fillMaxWidth(), colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer)) {
            Text(it, Modifier.padding(16.dp), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onErrorContainer)
        }
    }
}

@Composable
private fun Go(label: String, state: SignInState, enabled: Boolean, onClick: () -> Unit) =
    Button(onClick = onClick, enabled = enabled && !state.busy, modifier = Modifier.fillMaxWidth().height(52.dp)) { Text(label) }
