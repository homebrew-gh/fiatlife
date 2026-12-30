package com.fiatlife.app.ui.viewmodel

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.fiatlife.app.data.nostr.NostrSigner
import com.fiatlife.app.data.nostr.RemoteSigner
import com.fiatlife.app.data.nostr.RemoteSignerException
import com.fiatlife.app.data.server.AddressCode
import com.fiatlife.app.data.server.ApiError
import com.fiatlife.app.data.server.OtherPersonsChanges
import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.ServerSession
import com.fiatlife.app.data.server.SignInProblem
import com.fiatlife.app.data.server.Syncer
import com.fiatlife.app.data.server.Unreachable
import com.fiatlife.app.data.server.WIREGUARD
import com.fiatlife.app.data.server.explain
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import javax.inject.Inject

/** Finding the server. [SIGN_IN] is where it ends. */
enum class SignInStep { WELCOME, FIND, TYPE, SCAN, CONNECT, SIGN_IN }

data class SignInState(
    val step: SignInStep = SignInStep.SIGN_IN,
    /** The address that is asked about in [SignInStep.CONNECT]. */
    val address: String = "",
    val busy: Boolean = false,
    val problem: String? = null,
    /** The phone has to be told to trust the server's certificate first. */
    val untrusted: Boolean = false,
    /** A page the remote signer wants approval on. */
    val approve: String? = null,
    /** Set for an invited key that has no account yet. */
    val ticket: String? = null,
    /** Someone else's unsent changes are in the way of this sign-in. */
    val others: OtherPersonsChanges? = null,
    /** The address is being changed from Settings, by someone who is signed in until the new one answers. */
    val changing: Boolean = false
)

@HiltViewModel
class SignInViewModel @Inject constructor(private val session: ServerSession, store: RecordStore, private val syncer: Syncer) : ViewModel() {
    private val _state = MutableStateFlow(
        session.account.value.let {
            when {
                it.address.isNotEmpty() -> SignInState()
                // Setup goes on where it stopped, for example at installing the certificate.
                it.trying.isNotEmpty() -> SignInState(SignInStep.CONNECT, it.trying)
                else -> SignInState(SignInStep.WELCOME)
            }
        }
    )
    val state: StateFlow<SignInState> = _state.asStateFlow()
    val account = session.account

    /** Changes made on this phone that the server hasn't got: signing in as the same person sends them. */
    val waiting = combine(store.ledger, session.account) { l, a -> if (a.signedIn) 0 else l.edits.size }

    fun go(step: SignInStep) = _state.update { SignInState(step, it.address, changing = it.changing) }
    fun changeAddress() = _state.update { SignInState(SignInStep.FIND, changing = account.value.signedIn) }
    fun keepAddress() = _state.update { SignInState() }

    /** The code is only looked at here. Nothing is sent before the person has agreed to the address. */
    fun scanned(code: String) = when (val read = AddressCode.read(code)) {
        is AddressCode.Address -> agree(read.url.toString().trimEnd('/'))
        AddressCode.WireGuard -> notFound(WIREGUARD)
        AddressCode.Other -> notFound("That code isn't a server address. In StartOS, open FiatLife, choose Interfaces and click QR.")
    }

    fun typed(address: String) = try {
        agree(session.readAddress(address))
    } catch (e: SignInProblem) {
        failed(e.message.orEmpty())
    }

    private fun agree(address: String) = _state.update { SignInState(SignInStep.CONNECT, address, changing = it.changing) }
    private fun notFound(problem: String) = _state.update { SignInState(SignInStep.FIND, problem = problem, changing = it.changing) }

    fun connect() = run {
        val old = session.leaving()
        session.useAddress(_state.value.address)
        _state.update { SignInState() }
        // The old sign-in isn't used again. It ends by itself if it can't be reached now.
        if (old != null && !account.value.signedIn) viewModelScope.launch { runCatching { old.send("POST", "/auth/logout", null) } }
        syncer.request()
    }

    fun withPassword(username: String, password: String) = run { session.signInWithPassword(username, password); syncer.request() }
    fun withSigner(signer: NostrSigner) = run { nostr(signer) }
    fun withLink(link: String) = run { RemoteSigner.use(link, { page -> _state.update { it.copy(approve = page) } }) { nostr(it) } }

    private suspend fun nostr(signer: NostrSigner) {
        val ticket = session.signInWithNostr(signer)
        if (ticket != null) _state.update { it.copy(ticket = ticket) } else syncer.request()
    }

    fun join(username: String, name: String) = run {
        session.join(_state.value.ticket.orEmpty(), username, name)
        syncer.request()
    }

    fun answerOthers(goOn: Boolean) {
        val asked = _state.value.others ?: return
        // An invitation that made an account can't be used twice.
        _state.update { it.copy(others = null, ticket = null) }
        run { if (goOn) { session.signInAnyway(asked); syncer.request() } else session.decline(asked) }
    }

    fun failed(problem: String) = _state.update { it.copy(problem = problem) }
    fun checkAgain() = run { session.refresh() }
    fun signOut() = run { session.signOut() }

    private fun run(work: suspend () -> Unit) {
        if (_state.value.busy) return
        _state.update { it.copy(busy = true, problem = null, untrusted = false, approve = null) }
        viewModelScope.launch {
            try {
                work()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Unreachable) {
                _state.update { it.copy(problem = e.explain(), untrusted = e.reason == Unreachable.Reason.UNTRUSTED_CERTIFICATE) }
            } catch (e: SignInProblem) {
                failed(e.message.orEmpty())
            } catch (e: OtherPersonsChanges) {
                _state.update { it.copy(others = e) }
            } catch (e: RemoteSignerException) {
                failed(e.message.orEmpty())
            } catch (e: ApiError) {
                failed("Your server had a problem (${e.code.ifEmpty { e.status.toString() }}). Try again.")
            } finally {
                _state.update { it.copy(busy = false) }
            }
        }
    }
}
