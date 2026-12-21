package com.fiatlife.app

import android.os.Bundle
import android.os.SystemClock
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.fiatlife.app.data.security.BackSoon
import com.fiatlife.app.data.security.PinPrefs
import com.fiatlife.app.data.server.ServerSession
import com.fiatlife.app.data.server.Syncer
import com.fiatlife.app.ui.navigation.FiatLifeNavGraph
import com.fiatlife.app.ui.screens.login.SignInScreen
import com.fiatlife.app.ui.screens.pin.PinLockScreen
import com.fiatlife.app.ui.theme.FiatLifeTheme
import dagger.hilt.android.AndroidEntryPoint
import javax.inject.Inject

@AndroidEntryPoint
class MainActivity : ComponentActivity() {

    @Inject lateinit var pinPrefs: PinPrefs
    @Inject lateinit var session: ServerSession
    @Inject lateinit var syncer: Syncer

    private val locked = mutableStateOf(false)

    /** What the relay app kept here. Nothing reads or clears it now: the key may be someone's only copy. */
    companion object {
        val KEY_AUTH_TYPE = stringPreferencesKey("auth_type")
        val KEY_PRIVATE_KEY = stringPreferencesKey("private_key")
        val KEY_AMBER_PUBKEY = stringPreferencesKey("amber_pubkey")
        val KEY_SIGNER_PACKAGE = stringPreferencesKey("signer_package")
        val KEY_RELAY_URL = stringPreferencesKey("relay_url")
        val KEY_BLOSSOM_URL = stringPreferencesKey("blossom_url")
        val KEY_TRUST_SELF_SIGNED_LAN_TLS = booleanPreferencesKey("trust_self_signed_lan_tls")
    }

    private fun pinIsOn() = pinPrefs.isPinLockEnabled() && pinPrefs.hasPinSet()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (!BuildConfig.DEBUG) {
            window.setFlags(WindowManager.LayoutParams.FLAG_SECURE, WindowManager.LayoutParams.FLAG_SECURE)
        }
        locked.value = pinIsOn()

        setContent {
            val account by session.account.collectAsStateWithLifecycle()
            FiatLifeTheme {
                when {
                    !account.signedIn || account.household == null -> SignInScreen()
                    locked.value -> PinLockScreen(onUnlocked = { locked.value = false }, onVerifyPin = { pinPrefs.verifyPin(it) })
                    else -> FiatLifeNavGraph()
                }
            }
        }
    }

    override fun onStart() {
        super.onStart()
        syncer.visible(true)
    }

    override fun onPause() {
        super.onPause()
        if (BackSoon.locksOnLeaving(SystemClock.elapsedRealtime())) lock()
    }

    override fun onResume() {
        super.onResume()
        if (BackSoon.locksOnReturn(SystemClock.elapsedRealtime())) lock()
    }

    private fun lock() {
        if (session.account.value.signedIn && pinIsOn()) locked.value = true
    }

    override fun onStop() {
        super.onStop()
        syncer.visible(false)
    }
}
