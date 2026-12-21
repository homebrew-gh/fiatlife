package com.fiatlife.app.data.repository

import com.fiatlife.app.data.server.RecordStore
import com.fiatlife.app.data.server.RecordTypes.BILL
import com.fiatlife.app.data.server.RecordTypes.CREDIT_ACCOUNT
import com.fiatlife.app.domain.model.Bill
import com.fiatlife.app.domain.model.BillPayment
import com.fiatlife.app.domain.model.BillFrequency
import com.fiatlife.app.domain.model.BillGeneralCategory
import com.fiatlife.app.domain.model.BillSubcategory
import com.fiatlife.app.domain.model.CreditAccount
import com.fiatlife.app.domain.model.CreditAccountType
import com.fiatlife.app.domain.model.CreditStatementUpdate
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import java.util.UUID
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class CreditAccountRepository @Inject constructor(
    private val store: RecordStore,
    private val billRepository: BillRepository,
    private val files: FileRepository
) {
    fun getAllCreditAccounts(): Flow<List<CreditAccount>> = store.watch<CreditAccount>(CREDIT_ACCOUNT).decodeOnBackground()

    fun getCreditAccountById(id: String): Flow<CreditAccount?> = getAllCreditAccounts().map { list -> list.firstOrNull { it.id == id } }

    /** [was] is the account the screen started from, so only what the person changed is saved. */
    suspend fun saveCreditAccount(account: CreditAccount, inferPayment: Boolean = true, was: CreditAccount? = null): CreditAccount {
        val previous = account.id.takeIf { it.isNotBlank() }?.let { store.get<CreditAccount>(CREDIT_ACCOUNT, it) }
        val now = System.currentTimeMillis()
        val withId = if (account.id.isEmpty()) account.copy(id = UUID.randomUUID().toString(), createdAt = now, updatedAt = now) else account.copy(updatedAt = now)
        store.save(CREDIT_ACCOUNT, withId, was?.takeIf { it.id == withId.id })
        // From here on, with whatever else has changed on the account meanwhile.
        val ensured = ensureBillForAccount(store.get(CREDIT_ACCOUNT, withId.id) ?: withId)
        if (inferPayment) inferCreditPaymentFromBalanceDrop(previous, ensured)
        return ensured
    }

    suspend fun updateStatement(
        account: CreditAccount,
        update: CreditStatementUpdate
    ): CreditAccount {
        val updated = account.copy(
            currentBalance = update.balanceAfterPayment.coerceAtLeast(0.0),
            statementBalanceAsOfMillis = update.statementBalanceAsOfMillis,
            statementAmountDue = update.statementAmountDue?.coerceAtLeast(0.0),
            dueDay = update.dueDay.coerceIn(1, 31)
        )
        val saved = saveCreditAccount(updated, inferPayment = false, was = account)
        if (update.paymentAmount > 0.0) {
            val billId = saved.linkedBillId
            val bill = billId?.let { billRepository.getBillById(it).first() }
            if (bill != null) {
                val now = System.currentTimeMillis()
                billRepository.saveBill(
                    bill.copy(
                        paymentHistory = bill.paymentHistory +
                            BillPayment(now, update.paymentAmount),
                        isPaid = true,
                        lastPaidDate = now,
                        updatedAt = now
                    )
                )
            }
        }
        return saved
    }

    /** Ensure account-linked bills are in sync (monthly payment + optional annual fee bill). */
    private suspend fun ensureBillForAccount(account: CreditAccount): CreditAccount {
        val primaryUpdated = ensurePrimaryBillForAccount(account)
        val withFee = ensureAnnualFeeBill(primaryUpdated)
        return ensureHousingSatelliteBills(withFee)
    }

    private fun billSubcategoryForAccount(account: CreditAccount): BillSubcategory = when (account.type) {
        CreditAccountType.CREDIT_CARD -> BillSubcategory.CREDIT_CARD
        CreditAccountType.STUDENT_LOAN -> BillSubcategory.STUDENT_LOAN
        CreditAccountType.MORTGAGE -> BillSubcategory.MORTGAGE_RENT
        else -> BillSubcategory.OTHER_LOAN
    }

    /** Keep the account-linked payment reminder synchronized without deleting its history at zero balance. */
    private suspend fun ensurePrimaryBillForAccount(account: CreditAccount): CreditAccount {
        val subcategory = billSubcategoryForAccount(account)
        val allBills = billRepository.getAllBills().first()
        suspend fun updateLinkedBill(existing: Bill) {
            billRepository.saveBill(
                existing.copy(
                    name = account.name,
                    amount = if (account.currentBalance > 0.0) {
                        account.effectiveMonthlyPayment()
                    } else {
                        0.0
                    },
                    dueDay = account.dueDay,
                    subcategory = subcategory,
                    isRecurring = true,
                    isCancelled = false,
                    linkedCreditAccountId = account.id,
                    updatedAt = System.currentTimeMillis()
                )
            )
        }
        if (account.currentBalance > 0) {
            val existingByLinkedAccount = allBills.firstOrNull { it.linkedCreditAccountId == account.id }
            val existingLegacyByName = allBills.firstOrNull { bill ->
                bill.linkedCreditAccountId == null &&
                    bill.effectiveGeneralCategory == BillGeneralCategory.CREDIT_LOANS &&
                    bill.name.equals(account.name, ignoreCase = true) &&
                    bill.effectiveSubcategory == subcategory
            }
            val billId = account.linkedBillId
            if (billId != null) {
                val existing = billRepository.getBillById(billId).first()
                if (existing != null) {
                    updateLinkedBill(existing)
                    return account
                }
            }
            val existingCandidate = existingByLinkedAccount ?: existingLegacyByName
            if (existingCandidate != null) {
                updateLinkedBill(existingCandidate)
                if (account.linkedBillId != existingCandidate.id) {
                    val relinked = account.copy(linkedBillId = existingCandidate.id)
                    persistAccountWithoutEnsure(relinked)
                    return relinked
                }
                return account
            }
            return createAndLinkBill(account, subcategory)
        }

        val existingPaidOff = account.linkedBillId
            ?.let { billRepository.getBillById(it).first() }
            ?: allBills.firstOrNull { it.linkedCreditAccountId == account.id }
        if (existingPaidOff != null) {
            updateLinkedBill(existingPaidOff)
            if (account.linkedBillId != existingPaidOff.id) {
                val relinked = account.copy(linkedBillId = existingPaidOff.id)
                persistAccountWithoutEnsure(relinked)
                return relinked
            }
        }
        return account
    }

    /** For credit cards with annual fee configured, ensure a separate recurring fee bill exists and is linked. */
    private suspend fun ensureAnnualFeeBill(account: CreditAccount): CreditAccount {
        val hasAnnualFee = account.type == CreditAccountType.CREDIT_CARD &&
            account.annualFeeAmount > 0.0 &&
            account.annualFeeRenewalDateMillis != null

        if (!hasAnnualFee) {
            val linkedFeeId = account.annualFeeLinkedBillId
            if (linkedFeeId != null) {
                billRepository.getBillById(linkedFeeId).first()?.let { existing ->
                    billRepository.deleteBill(existing)
                }
                val cleared = account.copy(annualFeeLinkedBillId = null)
                persistAccountWithoutEnsure(cleared)
                return cleared
            }
            return account
        }

        val renewal = account.annualFeeRenewalDateMillis ?: return account
        val dueDay = dayOfMonthFromMillis(renewal)
        val billName = "${account.name} Annual Fee"

        val updateBill: (Bill) -> Bill = { existing ->
            existing.copy(
                name = billName,
                amount = account.annualFeeAmount,
                frequency = account.annualFeeFrequency,
                dueDay = dueDay,
                subcategory = BillSubcategory.FINANCE,
                isRecurring = true,
                renewalDateMillis = renewal,
                initialPurchaseDateMillis = renewal,
                linkedCreditAccountId = null,
                accountName = account.name,
                billerName = account.name,
                updatedAt = System.currentTimeMillis()
            )
        }

        val linkedFeeId = account.annualFeeLinkedBillId
        if (linkedFeeId != null) {
            val existingLinked = billRepository.getBillById(linkedFeeId).first()
            if (existingLinked != null) {
                billRepository.saveBill(updateBill(existingLinked))
                return account
            }
        }

        val existingByName = billRepository.getAllBills().first().firstOrNull { b ->
            b.linkedCreditAccountId == null &&
                b.name.equals(billName, ignoreCase = true) &&
                b.billerName.equals(account.name, ignoreCase = true)
        }
        if (existingByName != null) {
            billRepository.saveBill(updateBill(existingByName))
            val relinked = account.copy(annualFeeLinkedBillId = existingByName.id)
            persistAccountWithoutEnsure(relinked)
            return relinked
        }

        val feeBillId = UUID.randomUUID().toString()
        val feeBill = Bill(
            id = feeBillId,
            name = billName,
            amount = account.annualFeeAmount,
            subcategory = BillSubcategory.FINANCE,
            frequency = account.annualFeeFrequency,
            dueDay = dueDay,
            renewalDateMillis = renewal,
            initialPurchaseDateMillis = renewal,
            isRecurring = true,
            accountName = account.name,
            billerName = account.name,
            createdAt = System.currentTimeMillis(),
            updatedAt = System.currentTimeMillis()
        )
        billRepository.saveBill(feeBill)
        val linked = account.copy(annualFeeLinkedBillId = feeBillId)
        persistAccountWithoutEnsure(linked)
        return linked
    }

    private data class HousingLine(
        val escrowed: Boolean,
        val monthlyAmount: Double,
        val subcategory: BillSubcategory,
        val nameSuffix: String,
        val linkedId: String?,
        val applyId: (CreditAccount, String?) -> CreditAccount
    )

    private fun housingLines(account: CreditAccount): List<HousingLine> = listOf(
        HousingLine(
            escrowed = account.propertyTaxEscrowed,
            monthlyAmount = account.monthlyPropertyTax(),
            subcategory = BillSubcategory.PROPERTY_TAX,
            nameSuffix = "Property Tax",
            linkedId = account.linkedPropertyTaxBillId,
            applyId = { acc, id -> acc.copy(linkedPropertyTaxBillId = id) }
        ),
        HousingLine(
            escrowed = account.homeInsuranceEscrowed,
            monthlyAmount = account.monthlyHomeInsurance(),
            subcategory = BillSubcategory.HOME_INSURANCE,
            nameSuffix = "Home Insurance",
            linkedId = account.linkedHomeInsuranceBillId,
            applyId = { acc, id -> acc.copy(linkedHomeInsuranceBillId = id) }
        ),
        HousingLine(
            escrowed = account.hoaEscrowed,
            monthlyAmount = account.monthlyHoa.coerceAtLeast(0.0),
            subcategory = BillSubcategory.HOA,
            nameSuffix = "HOA",
            linkedId = account.linkedHoaBillId,
            applyId = { acc, id -> acc.copy(linkedHoaBillId = id) }
        ),
        HousingLine(
            escrowed = account.pmiEscrowed,
            monthlyAmount = account.monthlyPmi.coerceAtLeast(0.0),
            subcategory = BillSubcategory.OTHER,
            nameSuffix = "PMI",
            linkedId = account.linkedPmiBillId,
            applyId = { acc, id -> acc.copy(linkedPmiBillId = id) }
        )
    )

    private suspend fun ensureHousingSatelliteBills(account: CreditAccount): CreditAccount {
        if (account.type != CreditAccountType.MORTGAGE) {
            var next = account
            var changed = false
            for (line in housingLines(account)) {
                val id = line.linkedId ?: continue
                billRepository.getBillById(id).first()?.let { billRepository.deleteBill(it) }
                next = line.applyId(next, null)
                changed = true
            }
            if (changed) persistAccountWithoutEnsure(next)
            return next
        }

        var next = account
        var changed = false
        for (line in housingLines(next)) {
            val needed = !line.escrowed && line.monthlyAmount > 0.0
            if (!needed) {
                val id = line.linkedId
                if (id != null) {
                    billRepository.getBillById(id).first()?.let { billRepository.deleteBill(it) }
                    next = line.applyId(next, null)
                    changed = true
                }
                continue
            }
            val billName = "${next.name} ${line.nameSuffix}"
            val updateBill: (Bill) -> Bill = { existing ->
                existing.copy(
                    name = billName,
                    amount = line.monthlyAmount,
                    frequency = BillFrequency.MONTHLY,
                    dueDay = next.dueDay,
                    subcategory = line.subcategory,
                    isRecurring = true,
                    isCancelled = false,
                    linkedCreditAccountId = null,
                    accountName = next.name,
                    billerName = next.name,
                    updatedAt = System.currentTimeMillis()
                )
            }
            val linkedId = line.linkedId
            if (linkedId != null) {
                val existingLinked = billRepository.getBillById(linkedId).first()
                if (existingLinked != null) {
                    billRepository.saveBill(updateBill(existingLinked))
                    continue
                }
            }
            val existingByName = billRepository.getAllBills().first().firstOrNull { b ->
                b.linkedCreditAccountId == null &&
                    b.name.equals(billName, ignoreCase = true)
            }
            if (existingByName != null) {
                billRepository.saveBill(updateBill(existingByName))
                next = line.applyId(next, existingByName.id)
                changed = true
                continue
            }
            val billId = UUID.randomUUID().toString()
            val now = System.currentTimeMillis()
            billRepository.saveBill(
                Bill(
                    id = billId,
                    name = billName,
                    amount = line.monthlyAmount,
                    subcategory = line.subcategory,
                    frequency = BillFrequency.MONTHLY,
                    dueDay = next.dueDay,
                    isRecurring = true,
                    accountName = next.name,
                    billerName = next.name,
                    createdAt = now,
                    updatedAt = now
                )
            )
            next = line.applyId(next, billId)
            changed = true
        }
        if (changed) persistAccountWithoutEnsure(next)
        return next
    }

    private suspend fun createAndLinkBill(account: CreditAccount, billSubcategory: BillSubcategory): CreditAccount {
        val billId = UUID.randomUUID().toString()
        val bill = Bill(
            id = billId,
            name = account.name,
            amount = account.effectiveMonthlyPayment(),
            subcategory = billSubcategory,
            frequency = BillFrequency.MONTHLY,
            isRecurring = true,
            dueDay = account.dueDay,
            renewalDateMillis = null,
            initialPurchaseDateMillis = null,
            recurrenceUnit = null,
            recurrenceIntervalCount = 1,
            recurrenceTimezone = null,
            linkedCreditAccountId = account.id,
            createdAt = System.currentTimeMillis(),
            updatedAt = System.currentTimeMillis()
        )
        billRepository.saveBill(bill)
        val updated = account.copy(linkedBillId = billId)
        persistAccountWithoutEnsure(updated)
        return updated
    }

    suspend fun uploadAttachment(data: ByteArray, contentType: String, filename: String): Result<String> = files.add(data)
    suspend fun downloadAttachment(sha256: String): Result<ByteArray> = files.get(sha256)

    suspend fun deleteCreditAccount(account: CreditAccount) {
        (listOfNotNull(account.annualFeeLinkedBillId) + account.housingSatelliteBillIds()).forEach { store.delete(BILL, it) }
        store.delete(CREDIT_ACCOUNT, account.id)
    }

    private suspend fun persistAccountWithoutEnsure(account: CreditAccount) = store.save(CREDIT_ACCOUNT, account)

    private fun dayOfMonthFromMillis(millis: Long): Int {
        val cal = java.util.Calendar.getInstance()
        cal.timeInMillis = millis
        return cal.get(java.util.Calendar.DAY_OF_MONTH).coerceIn(1, 31)
    }

    private suspend fun inferCreditPaymentFromBalanceDrop(previous: CreditAccount?, current: CreditAccount) {
        if (previous == null) return
        if (!current.type.isRevolving && !current.type.isAmortizing) return
        val delta = previous.currentBalance - current.currentBalance
        if (delta <= 0.0) return
        val linkedBillId = current.linkedBillId ?: return
        val bill = billRepository.getBillById(linkedBillId).first() ?: return
        val now = System.currentTimeMillis()
        val payment = BillPayment(date = now, amount = delta)
        val hasNearby = bill.paymentHistory.any { existing ->
            kotlin.math.abs(existing.date - now) <= 90_000L && kotlin.math.abs(existing.amount - delta) <= 0.01
        }
        if (hasNearby) return
        billRepository.saveBill(
            bill.copy(
                paymentHistory = bill.paymentHistory + payment,
                isPaid = true,
                lastPaidDate = now
            )
        )
    }
}
