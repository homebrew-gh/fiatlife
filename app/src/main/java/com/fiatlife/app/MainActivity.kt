package com.fiatlife.app

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.lifecycle.lifecycleScope
import com.fiatlife.app.data.blossom.BlossomClient
import com.fiatlife.app.data.network.RelayTlsSettings
import com.fiatlife.app.data.network.RelayUrlValidator
import com.fiatlife.app.data.nostr.*
import com.fiatlife.app.data.repository.BillRepository
import com.fiatlife.app.data.repository.BillerRepository
import com.fiatlife.app.data.repository.BudgetRepository
import com.fiatlife.app.data.repository.BankAccountRepository
import com.fiatlife.app.data.repository.BitcoinWalletRepository
import com.fiatlife.app.data.repository.PhysicalCashRepository
import com.fiatlife.app.data.repository.CreditAccountRepository
import com.fiatlife.app.data.repository.CypherLogSubscriptionRepository
import com.fiatlife.app.data.repository.GoalRepository
import com.fiatlife.app.data.repository.SalaryRepository
import com.fiatlife.app.data.repository.AppSettingsRepository
import com.fiatlife.app.data.security.PinPrefs
import com.fiatlife.app.data.sync.AppVisibility
import com.fiatlife.app.ui.navigation.FiatLifeNavGraph
import com.fiatlife.app.ui.screens.login.LoginScreen
import com.fiatlife.app.ui.screens.login.RelaySetupScreen
import com.fiatlife.app.ui.screens.login.parseAmberResult
import com.fiatlife.app.ui.screens.pin.PinLockScreen
import com.fiatlife.app.ui.theme.FiatLifeTheme
import dagger.hilt.android.AndroidEntryPoint
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import java.util.concurrent.atomic.AtomicReference
import javax.inject.Inject

private const val TAG = "MainActivity"

@AndroidEntryPoint
class MainActivity : ComponentActivity() {

    @Inject lateinit var dataStore: DataStore<Preferences>
    @Inject lateinit var nostrClient: NostrClient
    @Inject lateinit var blossomClient: BlossomClient
    @Inject lateinit var pinPrefs: PinPrefs
    @Inject lateinit var salaryRepository: SalaryRepository
    @Inject lateinit var billRepository: BillRepository
    @Inject lateinit var billerRepository: BillerRepository
    @Inject lateinit var goalRepository: GoalRepository
    @Inject lateinit var creditAccountRepository: CreditAccountRepository
    @Inject lateinit var bankAccountRepository: BankAccountRepository
    @Inject lateinit var bitcoinWalletRepository: BitcoinWalletRepository
    @Inject lateinit var physicalCashRepository: PhysicalCashRepository
    @Inject lateinit var cypherLogSubscriptionRepository: CypherLogSubscriptionRepository
    @Inject lateinit var budgetRepository: BudgetRepository
    @Inject lateinit var appSettingsRepository: AppSettingsRepository
    @Inject lateinit var relayTlsSettings: RelayTlsSettings

    val amberSignerRef = AtomicReference<AmberSigner?>(null)
    lateinit var decryptLauncher: ActivityResultLauncher<Intent>
    lateinit var encryptLauncher: ActivityResultLauncher<Intent>
    lateinit var signLauncher: ActivityResultLauncher<Intent>

    private var needsPinUnlock = mutableStateOf(false)
    private var isInMainApp = false
    private var hasRestoredSession = false
    private var lastSyncAtMs = 0L
    private var syncInProgress = false

    companion object {
        private const val SYNC_COOLDOWN_MS = 5 * 60 * 1000L
        val KEY_AUTH_TYPE = stringPreferencesKey("auth_type")
        val KEY_PRIVATE_KEY = stringPreferencesKey("private_key")
        val KEY_AMBER_PUBKEY = stringPreferencesKey("amber_pubkey")
        val KEY_SIGNER_PACKAGE = stringPreferencesKey("signer_package")
        val KEY_RELAY_URL = stringPreferencesKey("relay_url")
        val KEY_BLOSSOM_URL = stringPreferencesKey("blossom_url")
        /** Accept self-signed TLS for wss/https to LAN/VPN hosts (Start9, WireGuard, etc.). */
        val KEY_TRUST_SELF_SIGNED_LAN_TLS = booleanPreferencesKey("trust_self_signed_lan_tls")
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()

        if (!BuildConfig.DEBUG) {
            window.setFlags(
                WindowManager.LayoutParams.FLAG_SECURE,
                WindowManager.LayoutParams.FLAG_SECURE
            )
        }

        if (pinPrefs.isPinLockEnabled() && pinPrefs.hasPinSet()) {
            needsPinUnlock.value = true
        }

        val mainHandler = Handler(Looper.getMainLooper())
        var resolvedSignerPackage: String? = null

        decryptLauncher = registerForActivityResult(
            ActivityResultContracts.StartActivityForResult()
        ) { result -> amberSignerRef.get()?.onDecryptResult(result) }

        encryptLauncher = registerForActivityResult(
            ActivityResultContracts.StartActivityForResult()
        ) { result -> amberSignerRef.get()?.onEncryptResult(result) }

        signLauncher = registerForActivityResult(
            ActivityResultContracts.StartActivityForResult()
        ) { result -> amberSignerRef.get()?.onSignResult(result) }

        var refresh by mutableIntStateOf(0)

        val amberLoginLauncher = registerForActivityResult(
            ActivityResultContracts.StartActivityForResult()
        ) { result ->
            val (pk, pkg) = parseAmberResult(result)
            val effectivePkg = pkg ?: resolvedSignerPackage
            Log.d(TAG, "Amber login: pk=${pk?.take(8)}..., pkg=$effectivePkg")
            if (pk != null && effectivePkg != null) {
                val pubkeyHex = amberPubkeyToHex(pk)
                lifecycleScope.launch {
                    dataStore.edit { prefs ->
                        prefs[KEY_AUTH_TYPE] = "amber"
                        prefs[KEY_AMBER_PUBKEY] = pubkeyHex
                        prefs[KEY_SIGNER_PACKAGE] = effectivePkg
                        prefs.remove(KEY_PRIVATE_KEY)
                    }
                    setupAmberSigner(pubkeyHex, effectivePkg)
                    mainHandler.post { refresh++ }
                }
            }
        }

        setContent {
            @Suppress("UNUSED_EXPRESSION")
            refresh

            val sessionState = remember(refresh) {
                runBlocking {
                    val prefs = dataStore.data.first()
                    val authType = prefs[KEY_AUTH_TYPE] ?: ""
                    val loggedIn = when (authType) {
                        "local" -> prefs[KEY_PRIVATE_KEY]?.isNotEmpty() == true
                        "amber" -> prefs[KEY_AMBER_PUBKEY]?.isNotEmpty() == true
                                && prefs[KEY_SIGNER_PACKAGE]?.isNotEmpty() == true
                        else -> false
                    }
                    val hasRelay = prefs[KEY_RELAY_URL]?.isNotBlank() == true
                    loggedIn to hasRelay
                }
            }
            val isLoggedIn = sessionState.first
            val hasRelayConfigured = sessionState.second

            LaunchedEffect(isLoggedIn, refresh) {
                if (isLoggedIn) restoreSession()
            }

            val pinLocked by needsPinUnlock
            var relaySetupLoading by remember { mutableStateOf(false) }
            var relaySetupStatus by remember { mutableStateOf("Connecting to relay…") }

            FiatLifeTheme {
                when {
                    !isLoggedIn -> {
                        isInMainApp = false
                        LoginScreen(
                            onNsecSubmit = { nsecOrHex ->
                                val keyBytes = nsecToBytes(nsecOrHex)
                                if (keyBytes != null) {
                                    val hex = keyBytes.toHex()
                                    runBlocking {
                                        dataStore.edit { prefs ->
                                            prefs[KEY_AUTH_TYPE] = "local"
                                            prefs[KEY_PRIVATE_KEY] = hex
                                            prefs.remove(KEY_AMBER_PUBKEY)
                                            prefs.remove(KEY_SIGNER_PACKAGE)
                                        }
                                    }
                                    setupLocalSigner(keyBytes)
                                    true
                                } else {
                                    val hex = nsecOrHex.trim()
                                    if (hex.length == 64 && hex.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }) {
                                        runBlocking {
                                            dataStore.edit { prefs ->
                                                prefs[KEY_AUTH_TYPE] = "local"
                                                prefs[KEY_PRIVATE_KEY] = hex
                                                prefs.remove(KEY_AMBER_PUBKEY)
                                                prefs.remove(KEY_SIGNER_PACKAGE)
                                            }
                                        }
                                        setupLocalSigner(hex.hexToByteArray())
                                        true
                                    } else false
                                }
                            },
                            onLoginSuccess = { mainHandler.post { refresh++ } },
                            onLaunchAmber = {
                                val intent = Intent(Intent.ACTION_VIEW, Uri.parse("nostrsigner:"))
                                intent.putExtra("type", "get_public_key")
                                intent.putExtra("permissions",
                                    """[{"type":"nip44_decrypt"},{"type":"nip44_encrypt"},{"type":"sign_event"},{"type":"sign_event","kind":22242},{"type":"sign_event","kind":24242},{"type":"sign_event","kind":30078},{"type":"sign_event","kind":37004},{"type":"sign_event","kind":5}]"""
                                )
                                resolvedSignerPackage = packageManager
                                    .queryIntentActivities(intent, 0)
                                    .firstOrNull()?.activityInfo?.packageName
                                Log.d(TAG, "Launching Amber, resolved package: $resolvedSignerPackage")
                                amberLoginLauncher.launch(intent)
                            }
                        )
                    }
                    pinLocked -> {
                        isInMainApp = false
                        PinLockScreen(
                            onUnlocked = {
                                needsPinUnlock.value = false
                                ensureRelayReconnect()
                            },
                            onVerifyPin = { pinPrefs.verifyPin(it) }
                        )
                    }
                    !hasRelayConfigured -> {
                        isInMainApp = false
                        RelaySetupScreen(
                            initialTrustSelfSignedLanTls = relayTlsSettings.trustSelfSignedLanTls,
                            onTrustTlsChange = { enabled ->
                                relayTlsSettings.applyTrustSelfSignedLanTls(enabled)
                                lifecycleScope.launch {
                                    relayTlsSettings.setTrustSelfSignedLanTls(enabled)
                                }
                            },
                            isLoading = relaySetupLoading,
                            loadingMessage = relaySetupStatus,
                            onSave = { relayInput, blossomInput, trustLanTls ->
                                if (relaySetupLoading) return@RelaySetupScreen
                                lifecycleScope.launch {
                                    relaySetupLoading = true
                                    val relayUrl = normalizeRelayUrl(relayInput)
                                    val blossomUrl = normalizeBlossomUrl(blossomInput)
                                    try {
                                        relaySetupStatus = "Saving relay settings…"
                                        relayTlsSettings.applyTrustSelfSignedLanTls(trustLanTls)
                                        relayTlsSettings.setTrustSelfSignedLanTls(trustLanTls)
                                        dataStore.edit { prefs ->
                                            prefs[KEY_RELAY_URL] = relayUrl
                                            prefs[KEY_BLOSSOM_URL] = blossomUrl
                                            prefs[KEY_TRUST_SELF_SIGNED_LAN_TLS] = trustLanTls
                                        }

                                        if (relayUrl.isNotBlank()) {
                                            val signer = nostrClient.currentSigner
                                            if (signer == null) {
                                                relaySetupStatus = "No signer configured. Sign out and sign in again."
                                                return@launch
                                            }
                                            relaySetupStatus = "Connecting to relay…"
                                            nostrClient.disconnect()
                                            nostrClient.connect(relayUrl, signer)
                                            val ready = nostrClient.awaitReady(12_000)
                                            relaySetupStatus = when {
                                                ready -> "Connected. Loading your data…"
                                                nostrClient.connectionState.value ->
                                                    "Connected but relay auth is still pending. Loading queued data…"
                                                else ->
                                                    "Could not connect to relay. Check the URL and enable Self-signed LAN certificate if using Start9."
                                            }
                                            nostrClient.currentSigner?.let { signer ->
                                                if (blossomUrl.isNotBlank()) blossomClient.configure(blossomUrl, signer)
                                            }
                                            syncFromRelayBlocking()
                                        }
                                        // Non-blocking: don't hold the onboarding UI while this publish finishes.
                                        if (blossomUrl.isNotBlank()) {
                                            this@MainActivity.lifecycleScope.launch {
                                                runCatching { appSettingsRepository.publishBlossomUrl(blossomUrl) }
                                            }
                                        }
                                    } finally {
                                        relaySetupLoading = false
                                    }
                                    mainHandler.post { refresh++ }
                                }
                            }
                        )
                    }
                    else -> {
                        isInMainApp = true
                        FiatLifeNavGraph(onLogout = { mainHandler.post { refresh++ } })
                    }
                }
            }
        }
    }

    override fun onPause() {
        super.onPause()
        if (isInMainApp && pinPrefs.isPinLockEnabled() && pinPrefs.hasPinSet()) {
            needsPinUnlock.value = true
        }
    }

    override fun onStart() {
        super.onStart()
        AppVisibility.visible = true
        // Background sync may have swapped in a prompt-less Amber signer.
        amberSignerRef.get()?.let { nostrClient.setSigner(it) }
    }

    override fun onStop() {
        super.onStop()
        AppVisibility.visible = false
    }

    override fun onResume() {
        super.onResume()
        if (needsPinUnlock.value) return
        // Run on every foreground return; signer/relay guards inside keep this cheap
        // and avoid timing issues where isInMainApp is still false during resume.
        ensureRelayReconnect()
    }

    /**
     * When returning to the app: reconnect to the relay if disconnected, then sync data.
     * Ensures the app is connected and up to date after being in background.
     */
    private fun ensureRelayReconnect() {
        lifecycleScope.launch {
            if (!nostrClient.hasSigner) return@launch
            val prefs = dataStore.data.first()
            val relayUrl = prefs[KEY_RELAY_URL] ?: ""
            if (relayUrl.isEmpty()) return@launch
            val needsReconnect = !nostrClient.connectionState.value
            if (needsReconnect) {
                Log.d(TAG, "Reconnecting to relay on resume")
                nostrClient.connect(relayUrl)
            }
            val now = System.currentTimeMillis()
            if (needsReconnect || now - lastSyncAtMs >= SYNC_COOLDOWN_MS) {
                lastSyncAtMs = now
                syncFromRelay()
            }
        }
    }

    private fun restoreSession() {
        lifecycleScope.launch {
            val prefs = dataStore.data.first()
            val authType = prefs[KEY_AUTH_TYPE] ?: return@launch

            when (authType) {
                "local" -> {
                    val hex = prefs[KEY_PRIVATE_KEY] ?: return@launch
                    if (hex.isNotEmpty()) {
                        setupLocalSigner(hex.hexToByteArray())
                        autoConnect(prefs)
                    }
                }
                "amber" -> {
                    val pubkey = prefs[KEY_AMBER_PUBKEY] ?: return@launch
                    val signerPkg = prefs[KEY_SIGNER_PACKAGE] ?: return@launch
                    if (pubkey.isNotEmpty() && signerPkg.isNotEmpty()) {
                        setupAmberSigner(pubkey, signerPkg)
                        autoConnect(prefs)
                    }
                }
            }
        }
    }

    private fun setupLocalSigner(privateKey: ByteArray) {
        val signer = LocalSigner(privateKey)
        amberSignerRef.set(null)
        nostrClient.setSigner(signer)
        Log.d(TAG, "Local signer configured: ${signer.pubkeyHex.take(8)}...")
    }

    private fun setupAmberSigner(pubkeyHex: String, signerPackage: String) {
        val signer = AmberSigner(this, pubkeyHex, signerPackage).apply {
            setLaunchDecrypt { decryptLauncher.launch(it) }
            setLaunchEncrypt { encryptLauncher.launch(it) }
            setLaunchSign { signLauncher.launch(it) }
        }
        amberSignerRef.set(signer)
        nostrClient.setSigner(signer)
        Log.d(TAG, "Amber signer configured: ${pubkeyHex.take(8)}...")
    }

    private suspend fun autoConnect(prefs: Preferences) {
        val relayUrl = prefs[KEY_RELAY_URL] ?: return
        val blossomUrl = prefs[KEY_BLOSSOM_URL]
        val authType = prefs[KEY_AUTH_TYPE] ?: return

        val signer: NostrSigner = when (authType) {
            "local" -> {
                val hex = prefs[KEY_PRIVATE_KEY] ?: return
                LocalSigner(hex.hexToByteArray())
            }
            "amber" -> amberSignerRef.get() ?: return
            else -> return
        }

        if (relayUrl.isNotEmpty()) {
            nostrClient.connect(relayUrl, signer)
            // Sync immediately -- if auth hasn't completed yet the REQ will
            // be queued and sent once the relay is fully ready.
            syncFromRelay()
        }
        if (!blossomUrl.isNullOrEmpty()) {
            blossomClient.configure(blossomUrl, signer)
        }
    }

    /**
     * One-shot sync all app data from the relay.
     * If auth is still pending the REQ messages will be queued and processed
     * once the relay is fully ready, so this is safe to call immediately after
     * [NostrClient.connect].
     */
    /**
     * Sync all app data from the relay. Runs syncs sequentially to avoid flooding the
     * message buffer and to reduce relay load, so events are less likely to be dropped.
     */
    fun syncFromRelay() {
        if (!nostrClient.hasSigner) return
        lifecycleScope.launch {
            if (syncInProgress) return@launch
            syncInProgress = true
            try {
                Log.d(TAG, "Starting one-shot sync from relay (sequential)")
                runCatching { syncSettingsFromRelay() }.onFailure { Log.w(TAG, "Settings sync: ${it.message}") }
                salaryRepository.prepareForInitialRelaySync()
                budgetRepository.prepareForInitialRelaySync()
                try { salaryRepository.syncFromNostr() } catch (e: Exception) { Log.w(TAG, "Salary sync: ${e.message}") }
                try { billRepository.syncFromNostr() } catch (e: Exception) { Log.w(TAG, "Bill sync: ${e.message}") }
                try { budgetRepository.syncFromNostr() } catch (e: Exception) { Log.w(TAG, "Budget sync: ${e.message}") }
                try { goalRepository.syncFromNostr() } catch (e: Exception) { Log.w(TAG, "Goal sync: ${e.message}") }
                try { creditAccountRepository.syncFromNostr() } catch (e: Exception) { Log.w(TAG, "Credit account sync: ${e.message}") }
                try { bankAccountRepository.syncFromNostr() } catch (e: Exception) { Log.w(TAG, "Bank account sync: ${e.message}") }
                try { bitcoinWalletRepository.syncFromNostr() } catch (e: Exception) { Log.w(TAG, "Bitcoin wallet sync: ${e.message}") }
                try { physicalCashRepository.syncFromNostr() } catch (e: Exception) { Log.w(TAG, "Physical cash sync: ${e.message}") }
                try { billerRepository.syncFromNostr() } catch (e: Exception) { Log.w(TAG, "Biller sync: ${e.message}") }
                try { cypherLogSubscriptionRepository.syncFromRelay() } catch (e: Exception) { Log.w(TAG, "CypherLog sync: ${e.message}") }
                Log.d(TAG, "Sync from relay finished")
            } finally {
                syncInProgress = false
            }
        }
    }

    private suspend fun syncFromRelayBlocking() {
        if (!nostrClient.hasSigner) return
        Log.d(TAG, "Starting blocking one-shot sync from relay (sequential)")
        runCatching { syncSettingsFromRelay() }.onFailure { Log.w(TAG, "Settings sync: ${it.message}") }
        salaryRepository.prepareForInitialRelaySync()
        budgetRepository.prepareForInitialRelaySync()
        runCatching { salaryRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Salary sync: ${it.message}") }
        runCatching { billRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Bill sync: ${it.message}") }
        runCatching { budgetRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Budget sync: ${it.message}") }
        runCatching { goalRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Goal sync: ${it.message}") }
        runCatching { creditAccountRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Credit account sync: ${it.message}") }
        runCatching { bankAccountRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Bank account sync: ${it.message}") }
        runCatching { bitcoinWalletRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Bitcoin wallet sync: ${it.message}") }
        runCatching { physicalCashRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Physical cash sync: ${it.message}") }
        runCatching { billerRepository.syncFromNostr() }.onFailure { Log.w(TAG, "Biller sync: ${it.message}") }
        runCatching { cypherLogSubscriptionRepository.syncFromRelay() }.onFailure { Log.w(TAG, "CypherLog sync: ${it.message}") }
    }

    private suspend fun syncSettingsFromRelay() {
        val remote = appSettingsRepository.fetchSettingsFromRelay() ?: return
        if (remote.blossomUrl.isBlank()) return
        val normalizedBlossom = normalizeBlossomUrl(remote.blossomUrl)
        dataStore.edit { prefs ->
            prefs[KEY_BLOSSOM_URL] = normalizedBlossom
        }
        nostrClient.currentSigner?.let { signer ->
            blossomClient.configure(normalizedBlossom, signer)
        }
    }

    private fun normalizeRelayUrl(url: String): String = RelayUrlValidator.normalize(url)

    private fun normalizeBlossomUrl(url: String): String {
        val trimmed = url.trim()
        if (trimmed.isEmpty()) return trimmed
        if (trimmed.startsWith("https://") || trimmed.startsWith("http://")) return trimmed
        return "https://$trimmed"
    }
}
