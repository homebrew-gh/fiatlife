package com.fiatlife.app.ui.viewmodel

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.fiatlife.app.data.repository.BankAccountRepository
import com.fiatlife.app.data.repository.BillRepository
import com.fiatlife.app.data.repository.BillerRepository
import com.fiatlife.app.data.repository.CreditAccountRepository
import com.fiatlife.app.data.server.HouseholdView
import com.fiatlife.app.data.server.Person
import com.fiatlife.app.domain.model.BankAccount
import com.fiatlife.app.domain.model.Bill
import com.fiatlife.app.domain.model.BillPayment
import com.fiatlife.app.domain.model.BillSource
import com.fiatlife.app.domain.model.BillWithSource
import com.fiatlife.app.domain.model.Biller
import com.fiatlife.app.domain.model.CreditAccount
import com.fiatlife.app.domain.model.CreditStatementUpdate
import com.fiatlife.app.domain.model.StatementEntry
import com.fiatlife.app.domain.model.balanceAfterPayment
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import javax.inject.Inject

@HiltViewModel
class BillDetailViewModel @Inject constructor(
    savedStateHandle: SavedStateHandle,
    private val repository: BillRepository,
    private val creditAccountRepository: CreditAccountRepository,
    private val bankAccountRepository: BankAccountRepository,
    private val billerRepository: BillerRepository,
    view: HouseholdView
) : ViewModel() {
    private val _message = MutableStateFlow("")
    val message: StateFlow<String> = _message.asStateFlow()

    /** Attached in the open form; they join the bill when it's saved. */
    private val _addedFiles = MutableStateFlow<List<StatementEntry>>(emptyList())
    val addedFiles: StateFlow<List<StatementEntry>> = _addedFiles.asStateFlow()

    fun uploadAttachment(data: ByteArray, contentType: String, filename: String) {
        viewModelScope.launch {
            repository.uploadAttachment(data, contentType, filename)
                .onSuccess { hash -> _addedFiles.update { it + StatementEntry(hash = hash, addedAt = System.currentTimeMillis(), label = filename) } }
                .onFailure { e -> _message.value = "Couldn't attach that file: ${e.message}" }
        }
    }

    fun forgetAddedFiles() { _addedFiles.value = emptyList() }

    val billId: String = checkNotNull(savedStateHandle["billId"]) { "billId required" }

    val people: StateFlow<List<Person>> = view.people.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5000), emptyList())

    val billWithSource: StateFlow<BillWithSource?> = repository.getBillById(billId).map { bill ->
        bill?.let { BillWithSource(it, BillSource.NATIVE, null) }
    }.stateIn(
        scope = viewModelScope,
        started = SharingStarted.WhileSubscribed(5000),
        initialValue = null
    )

    val bill: StateFlow<Bill?> = billWithSource.map { it?.bill }.stateIn(
        scope = viewModelScope,
        started = SharingStarted.WhileSubscribed(5000),
        initialValue = null
    )

    val linkedCreditAccount: StateFlow<CreditAccount?> = bill.flatMapLatest { b ->
        val id = b?.linkedCreditAccountId
        if (id != null) creditAccountRepository.getCreditAccountById(id) else flowOf(null)
    }.stateIn(
        scope = viewModelScope,
        started = SharingStarted.WhileSubscribed(5000),
        initialValue = null
    )

    val creditAccounts: StateFlow<List<CreditAccount>> = creditAccountRepository.getAllCreditAccounts()
        .stateIn(
            scope = viewModelScope,
            started = SharingStarted.WhileSubscribed(5000),
            initialValue = emptyList()
        )

    val bankAccounts: StateFlow<List<BankAccount>> = bankAccountRepository.getAllBankAccounts()
        .stateIn(
            scope = viewModelScope,
            started = SharingStarted.WhileSubscribed(5000),
            initialValue = emptyList()
        )

    val billers: StateFlow<List<Biller>> = billerRepository.getAllBillers()
        .stateIn(
            scope = viewModelScope,
            started = SharingStarted.WhileSubscribed(5000),
            initialValue = emptyList()
        )

    fun recordPayment(bill: Bill) {
        if (bill.isCreditOrLoan()) return
        viewModelScope.launch {
            recordPaymentWithAmount(bill, bill.effectiveAmountDue(), null)
        }
    }

    fun recordPaymentWithAmount(bill: Bill, amount: Double, newBalance: Double?) {
        viewModelScope.launch {
            val payment = BillPayment(date = System.currentTimeMillis(), amount = amount)
            val updatedCcDetails = bill.creditCardDetails?.let { cc ->
                val balance = newBalance ?: (cc.currentBalance - amount).coerceAtLeast(0.0)
                cc.copy(currentBalance = balance)
            }
            val updatedBill = bill.copy(
                paymentHistory = bill.paymentHistory + payment,
                isPaid = true,
                lastPaidDate = payment.date,
                creditCardDetails = updatedCcDetails
            )
            repository.saveBill(updatedBill, bill)
            bill.linkedCreditAccountId?.let { accountId ->
                creditAccountRepository.getCreditAccountById(accountId).first()?.let { acc ->
                    val balance = newBalance ?: acc.balanceAfterPayment(amount)
                    creditAccountRepository.saveCreditAccount(
                        acc.copy(currentBalance = balance),
                        inferPayment = false
                    )
                }
            }
        }
    }

    fun deleteBill(item: BillWithSource) {
        viewModelScope.launch {
            item.bill.linkedBillerId?.let { billerId ->
                billerRepository.unlinkIfLinkedToBill(billerId, item.bill.id)
            }
            repository.deleteBill(item.bill)
        }
    }

    fun saveBill(bill: Bill) {
        val item = billWithSource.value ?: return
        val withFiles = bill.copy(statementEntries = (bill.statementEntries + _addedFiles.value).distinctBy { it.hash })
        forgetAddedFiles()
        viewModelScope.launch {
            val previousBill = item.bill
            val reconciled = reconcileNativeBillerForSave(withFiles, previousBill)
            val saved = repository.saveBill(reconciled, previousBill)
            val newLinkedId = saved.linkedCreditAccountId
            val oldLinkedId = previousBill.linkedCreditAccountId
            if (oldLinkedId != null && oldLinkedId != newLinkedId) {
                creditAccountRepository.getCreditAccountById(oldLinkedId).first()?.let { acc ->
                    creditAccountRepository.saveCreditAccount(acc.copy(linkedBillId = null))
                }
            }
            if (newLinkedId != null) {
                creditAccountRepository.getCreditAccountById(newLinkedId).first()?.let { acc ->
                    creditAccountRepository.saveCreditAccount(acc.copy(linkedBillId = saved.id))
                }
            }
            previousBill.linkedBillerId
                ?.takeIf { it != saved.linkedBillerId }
                ?.let { oldBillerId ->
                    billerRepository.unlinkIfLinkedToBill(oldBillerId, saved.id)
                }
            saved.linkedBillerId?.let { billerId ->
                billerRepository.linkToBill(billerId, saved.id)
            }
        }
    }

    fun clearMessage() {
        _message.update { "" }
    }

    fun updateStatement(account: CreditAccount, update: CreditStatementUpdate) {
        viewModelScope.launch {
            try {
                creditAccountRepository.updateStatement(account, update)
            } catch (e: Exception) {
                _message.update { "Statement update failed: ${e.message}" }
            }
        }
    }

    suspend fun getStatementBytes(hash: String): Result<ByteArray> =
        repository.downloadAttachment(hash)

    private suspend fun reconcileNativeBillerForSave(incoming: Bill, previous: Bill?): Bill {
        val requestedName = incoming.billerName.trim()
        if (requestedName.isBlank()) {
            previous?.linkedBillerId?.let { oldId ->
                billerRepository.unlinkIfLinkedToBill(oldId, incoming.id)
            }
            return incoming.copy(linkedBillerId = null, billerName = "")
        }
        val existingById = incoming.linkedBillerId?.let { billerRepository.getById(it) }
        val finalBiller = if (existingById != null &&
            billerRepository.normalize(existingById.name) == billerRepository.normalize(requestedName)
        ) {
            if (existingById.name != requestedName) {
                billerRepository.saveBiller(existingById.copy(name = requestedName))
            } else existingById
        } else {
            billerRepository.getOrCreateByName(requestedName)
        }
        return incoming.copy(
            linkedBillerId = finalBiller.id,
            billerName = finalBiller.name
        )
    }
}
