package com.fiatlife.app.ui.viewmodel

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.fiatlife.app.data.nostr.NostrSigner
import com.fiatlife.app.data.nostr.RemoteSigner
import com.fiatlife.app.data.nostr.RemoteSignerException
import com.fiatlife.app.data.server.ApiError
import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.ServerSession
import com.fiatlife.app.data.server.SignInProblem
import com.fiatlife.app.data.server.Syncer
import com.fiatlife.app.data.server.Unreachable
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

data class SignInState(
    val busy: Boolean = false,
    val problem: String? = null,
    /** The phone has to be told to trust the server's certificate first. */
    val untrusted: Boolean = false,
    /** True while the address is being entered or changed. */
    val askAddress: Boolean = false,
    /** A page the remote signer wants approval on. */
    val approve: String? = null,
    /** Set for an invited key that has no account yet. */
    val ticket: String? = null
)

@HiltViewModel
class SignInViewModel @Inject constructor(private val session: ServerSession, store: RecordStore, private val syncer: Syncer) : ViewModel() {
    private val _state = MutableStateFlow(SignInState(askAddress = session.account.value.address.isEmpty()))
    val state: StateFlow<SignInState> = _state.asStateFlow()
    val account = session.account

    /** Changes made on this phone that the server hasn't got: signing in as the same person sends them. */
    val waiting = combine(store.ledger, session.account) { l, a -> if (a.signedIn) 0 else l.edits.size }

    fun changeAddress() = _state.update { SignInState(askAddress = true) }

    fun useAddress(typed: String) = run {
        session.useAddress(typed)
        _state.update { SignInState() }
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
