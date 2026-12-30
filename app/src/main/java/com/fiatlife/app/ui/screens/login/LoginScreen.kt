package com.fiatlife.app.ui.screens.login

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.SystemClock
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.ActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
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
import androidx.compose.material3.AlertDialog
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
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.fiatlife.app.ui.components.AppCard
import com.fiatlife.app.data.nostr.AmberSigner
import com.fiatlife.app.data.nostr.amberPubkeyToHex
import com.fiatlife.app.data.security.BackSoon
import com.fiatlife.app.ui.viewmodel.SignInState
import com.fiatlife.app.ui.viewmodel.SignInStep
import com.fiatlife.app.ui.viewmodel.SignInViewModel

private const val TRUST_GUIDE = "https://scrappletown.com/start9/#root-ca"
private const val SETUP_GUIDE = "https://scrappletown.com/get-started/"

/** Everything before the app itself: finding the server, trusting its certificate, and who this is. */
@Composable
fun SignInScreen(viewModel: SignInViewModel) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val account by viewModel.account.collectAsStateWithLifecycle()
    val waiting by viewModel.waiting.collectAsStateWithLifecycle(0)

    if (state.step == SignInStep.SCAN) {
        Surface(Modifier.fillMaxSize()) {
            ScanScreen(
                onCode = viewModel::scanned,
                onFailed = { viewModel.go(SignInStep.TYPE); viewModel.failed("The camera can't be used, so type the address.") },
                onType = { viewModel.go(SignInStep.TYPE) },
                onBack = { viewModel.go(SignInStep.FIND) }
            )
        }
        return
    }
    state.others?.let { asked ->
        val it = if (asked.count == 1) "it" else "them"
        AlertDialog(
            onDismissRequest = { viewModel.answerOthers(false) },
            title = { Text("Drop someone else's changes?") },
            text = { Text("This phone holds ${changes(asked.count)} by another person that never reached the server. Signing in as you removes $it for good. To keep $it, let that person sign in here first.") },
            confirmButton = { TextButton(onClick = { viewModel.answerOthers(true) }) { Text("Drop and sign in", color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton(onClick = { viewModel.answerOthers(false) }) { Text("Cancel") } }
        )
    }
    val back: (() -> Unit)? = when (state.step) {
        SignInStep.TYPE, SignInStep.CONNECT -> { { viewModel.go(SignInStep.FIND) } }
        SignInStep.FIND -> if (account.address.isEmpty()) { { viewModel.go(SignInStep.WELCOME) } } else viewModel::keepAddress
        else -> null
    }
    BackHandler(back != null) { if (!state.busy) back?.invoke() }

    Surface(Modifier.fillMaxSize()) {
        Column(
            Modifier.fillMaxSize().systemBarsPadding().imePadding().verticalScroll(rememberScrollState()).padding(24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(16.dp)
        ) {
            Icon(Icons.Filled.AttachMoney, contentDescription = null, modifier = Modifier.size(56.dp), tint = MaterialTheme.colorScheme.primary)
            Text("FiatLife", style = MaterialTheme.typography.headlineLarge, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary)
            if (waiting > 0) Note("${changes(waiting)} on this phone still need${if (waiting == 1) "s" else ""} to reach your server. Sign in as the same person to send ${if (waiting == 1) "it" else "them"}.")
            when (state.step) {
                SignInStep.WELCOME -> WelcomeStep(viewModel)
                SignInStep.FIND -> FindStep(state, viewModel)
                SignInStep.TYPE -> TypeStep(state, account.address, viewModel::typed)
                SignInStep.CONNECT -> ConnectStep(state, account.address, viewModel::connect)
                else -> when {
                    account.signedIn -> NoHousehold(state, viewModel)
                    state.ticket != null -> JoinStep(state, viewModel::join)
                    else -> SignInStep(state, account.address, viewModel)
                }
            }
            if (back != null) TextButton(onClick = back, enabled = !state.busy) {
                Text(if (state.step == SignInStep.FIND && account.address.isNotEmpty()) "Cancel" else "Back")
            }
        }
    }
}

private fun changes(n: Int) = if (n == 1) "1 change" else "$n changes"

@Composable
private fun WelcomeStep(viewModel: SignInViewModel) {
    val links = LocalUriHandler.current
    Lead("Your household's bills, pay, budget, debt and net worth, on a server you own.")
    Lead("FiatLife keeps your records on a server you own, so set that up first.")
    Button(onClick = { viewModel.go(SignInStep.FIND) }, modifier = Modifier.fillMaxWidth().height(52.dp)) { Text("My server is ready") }
    OutlinedButton(onClick = { runCatching { links.openUri(SETUP_GUIDE) } }, modifier = Modifier.fillMaxWidth().height(52.dp)) { Text("Show me how") }
}

@Composable
private fun FindStep(state: SignInState, viewModel: SignInViewModel) {
    val context = LocalContext.current
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed -> viewModel.go(if (allowed) SignInStep.SCAN else SignInStep.TYPE) }
    Title("Find your server")
    Lead("In StartOS, open FiatLife, choose Interfaces and click QR next to the address.")
    Outcome(state)
    Go("Scan the code", state, true) {
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) viewModel.go(SignInStep.SCAN)
        else {
            // From Settings, the PIN would otherwise be asked for after Android's own question.
            BackSoon.expect(SystemClock.elapsedRealtime())
            ask.launch(Manifest.permission.CAMERA)
        }
    }
    OutlinedButton(onClick = { viewModel.go(SignInStep.TYPE) }, modifier = Modifier.fillMaxWidth().height(52.dp)) { Text("Type the address instead") }
}

@Composable
private fun TypeStep(state: SignInState, current: String, onUse: (String) -> Unit) {
    var address by rememberSaveable { mutableStateOf(current) }
    Title("Type the address")
    Lead("In StartOS, open FiatLife and choose Interfaces. Use an address that begins with https://.")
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
    Go("Continue", state, address.isNotBlank()) { onUse(address) }
}

@Composable
private fun ConnectStep(state: SignInState, current: String, onConnect: () -> Unit) {
    Title("Connect to ${state.address}?")
    if (state.changing && state.address != current) Lead("You'll sign in again there. Everything on this phone stays, including changes that aren't sent yet.")
    Outcome(state)
    if (state.untrusted) TrustSteps()
    Go(if (state.problem != null) "Try again" else "Connect", state, true, onConnect)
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
                "Get your server's Root CA file onto this phone. The guide shows where to download it.",
                "In this phone's Settings, open Security & privacy, then More security & privacy (or More security settings), then Encryption & credentials.",
                "Tap Install a certificate, then CA certificate, then Install anyway, and pick the file.",
                "Come back here and try again."
            ).forEachIndexed { i, step -> Text("${i + 1}. $step", style = MaterialTheme.typography.bodyMedium) }
            Text("Android will warn that the certificate's owner could watch your traffic. The owner here is your own server.", style = MaterialTheme.typography.bodySmall)
            OutlinedButton(onClick = { runCatching { links.openUri(TRUST_GUIDE) } }, modifier = Modifier.fillMaxWidth()) { Text("Open the guide") }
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
    var withKey by rememberSaveable { mutableStateOf(false) }
    val amber = rememberAmber(viewModel)
    val installed = remember { context.packageManager.queryIntentActivities(signerIntent(), 0).isNotEmpty() }

    Title("Sign in")
    Lead("Use the username and password you saved when you set up FiatLife.")
    Outcome(state)
    if (state.untrusted) TrustSteps()
    val signIn = { if (username.isNotBlank() && password.isNotEmpty()) viewModel.withPassword(username, password) }
    // The marks tell a password manager which field is which.
    OutlinedTextField(
        value = username,
        onValueChange = { username = it },
        label = { Text("Username") },
        singleLine = true,
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
        modifier = Modifier.fillMaxWidth().semantics { contentType = ContentType.Username }
    )
    OutlinedTextField(
        value = password,
        onValueChange = { password = it },
        label = { Text("Password") },
        singleLine = true,
        visualTransformation = PasswordVisualTransformation(),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Go),
        keyboardActions = KeyboardActions(onGo = { signIn() }),
        modifier = Modifier.fillMaxWidth().semantics { contentType = ContentType.Password }
    )
    Go("Sign in", state, username.isNotBlank() && password.isNotEmpty(), signIn)

    HorizontalDivider()
    TextButton(onClick = { withKey = !withKey }) { Text("Use a Nostr key instead") }
    if (withKey) {
        if (installed) OutlinedButton(onClick = amber, enabled = !state.busy, modifier = Modifier.fillMaxWidth()) { Text("Sign in with Amber") }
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
            OutlinedButton(onClick = { runCatching { links.openUri(page) } }, modifier = Modifier.fillMaxWidth()) { Text("Open its page") }
        }
        OutlinedButton(onClick = { viewModel.withLink(link) }, enabled = link.isNotBlank() && !state.busy, modifier = Modifier.fillMaxWidth()) { Text("Sign in with signer link") }
    }
    HorizontalDivider()
    Text(address, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    TextButton(onClick = viewModel::changeAddress, enabled = !state.busy) { Text("Change address") }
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
private fun Title(text: String) = Text(text, style = MaterialTheme.typography.titleLarge, textAlign = TextAlign.Center)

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
