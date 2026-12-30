package com.fiatlife.app.domain.model

import kotlinx.serialization.Serializable

/**
 * Where paychecks go (SCHEMA §2.12). Mirrors web `lib/deposits.ts`. None of this changes a balance:
 * the bank, NoMoXcel or the person says what an account holds.
 */
enum class GoesTo(val label: String, /** Money put away rather than kept to spend. */ val saved: Boolean) {
    CHECKING("Checking", false),
    SAVINGS("Savings", true),
    INVESTMENT("Investments", true),
    BITCOIN("Bitcoin", true),
    OTHER("Somewhere else", false);

    companion object {
        fun of(name: String?): GoesTo? = entries.firstOrNull { it.name == name }
    }
}

/** One part of a paycheck, and where it went. */
@Serializable
data class PaycheckDeposit(
    val id: String = "",
    val accountName: String = "",
    val amount: Double = 0.0,
    val goesTo: String? = null,
    val accountId: String? = null
)

/** An account pay can be sent to. [id] is null for one that isn't in the app. */
data class Place(val id: String?, val name: String, val goesTo: GoesTo) {
    val key: String get() = id ?: "$goesTo:${plain(name)}"
}

private fun plain(name: String) = name.trim().lowercase()

fun placesFrom(accounts: List<BankAccount>, wallets: List<BitcoinWallet>): List<Place> =
    accounts.map {
        Place(it.id, it.name, when (it.accountType) {
            BankAccountType.CHECKING -> GoesTo.CHECKING
            BankAccountType.SAVINGS -> GoesTo.SAVINGS
            else -> GoesTo.INVESTMENT
        })
    } + wallets.map { Place(it.id, it.name, GoesTo.BITCOIN) }

private val BITCOIN_NAME = Regex("\\b(river|bitcoin|btc|sats|strike|swan)\\b", RegexOption.IGNORE_CASE)
private val INVESTMENT_NAME = Regex("invest|retire|broker|\\bira\\b|401|\\bhsa\\b", RegexOption.IGNORE_CASE)

private fun place(name: String, goesTo: String?, accountId: String?, type: AccountType, places: List<Place>): Place {
    val chosen = GoesTo.of(goesTo)
    (places.firstOrNull { accountId != null && it.id == accountId } ?: places.firstOrNull { plain(it.name) == plain(name) && (chosen == null || chosen == it.goesTo) })?.let { return it }
    return Place(null, name.ifBlank { "Unnamed account" }, chosen ?: when (type) {
        AccountType.OTHER -> GoesTo.OTHER
        AccountType.INVESTMENT -> GoesTo.INVESTMENT
        AccountType.SAVINGS, AccountType.MONEY_MARKET -> GoesTo.SAVINGS
        // Checking was the default, so the name can know better.
        AccountType.CHECKING -> when {
            BITCOIN_NAME.containsMatchIn(name) -> GoesTo.BITCOIN
            INVESTMENT_NAME.containsMatchIn(name) -> GoesTo.INVESTMENT
            name.contains("saving", ignoreCase = true) -> GoesTo.SAVINGS
            else -> GoesTo.CHECKING
        }
    })
}

/** Where a deposit goes: its account as it is now, else what was chosen, else what the name suggests. */
fun placeOf(d: DirectDeposit, places: List<Place>): Place = place(d.accountName, d.goesTo, d.accountId, d.accountType, places)
fun placeOf(d: PaycheckDeposit, places: List<Place>): Place = place(d.accountName, d.goesTo, d.accountId, AccountType.CHECKING, places)

private fun cents(n: Double): Double = Math.round(n * 100) / 100.0
private fun total(list: List<PaycheckDeposit>) = cents(list.sumOf { it.amount })

/** A paycheck split the usual way, in whole cents. */
fun usualDeposits(deposits: List<DirectDeposit>, netPay: Double): List<PaycheckDeposit> {
    val net = cents(netPay.coerceAtLeast(0.0))
    val rest = deposits.sortedBy { it.sortOrder }.firstOrNull { it.isRemainder }?.id
    val list = PaycheckCalculator.calculateDepositAllocations(deposits, net).map { (d, amount) ->
        PaycheckDeposit(d.id, d.accountName, cents(amount), placeOf(d, emptyList()).goesTo.name, d.accountId)
    }
    return takeRest(list, rest, net).filter { it.amount > 0 || it.id == rest }
}

/** [list] with one deposit, [rest], getting whatever the others leave. */
fun takeRest(list: List<PaycheckDeposit>, rest: String?, net: Double): List<PaycheckDeposit> =
    list.map { d -> if (d.id == rest) d.copy(amount = cents(net - total(list.filter { it.id != rest })).coerceAtLeast(0.0)) else d }

/** Pay the deposits leave out. Negative when they come to more than the pay. */
fun unassigned(list: List<PaycheckDeposit>, net: Double): Double = cents(net - total(list))

val PaycheckLogEntry.depositsRecorded: Boolean get() = !deposits.isNullOrEmpty()

/** With the usual split, unless there is none: then nothing is said. */
fun PaycheckLogEntry.withUsualDeposits(config: SalaryConfig): PaycheckLogEntry =
    if (depositsRecorded) this else copy(deposits = usualDeposits(config.directDeposits, netPay).ifEmpty { null })

/** The usual split on some paychecks that don't say where they went. */
fun SalaryConfig.fillDeposits(ids: Set<String>): SalaryConfig = copy(paycheckLog = paycheckLog.map { if (it.id in ids) it.withUsualDeposits(this) else it })

data class PlaceTotal(val place: Place, val amount: Double)

/** What each place got from some paychecks, most first, and the paychecks that don't say. */
data class DepositTotals(val places: List<PlaceTotal>, val unrecorded: List<PaycheckLogEntry>, val unassigned: Double) {
    val all: Double get() = places.sumOf { it.amount } + unassigned
    val saved: Double get() = places.filter { it.place.goesTo.saved }.sumOf { it.amount }
}

fun depositTotals(logs: List<PaycheckLogEntry>, places: List<Place>): DepositTotals {
    val said = logs.filter { it.depositsRecorded }
    val by = said.flatMap { it.deposits.orEmpty() }.map { placeOf(it, places) to it.amount }.groupBy { it.first.key }
    return DepositTotals(
        by.values.map { list -> PlaceTotal(list.first().first, cents(list.sumOf { it.second })) }.filter { it.amount > 0 }.sortedByDescending { it.amount },
        logs.filter { !it.depositsRecorded && it.netPay > 0 },
        cents(said.sumOf { unassigned(it.deposits.orEmpty(), it.netPay).coerceAtLeast(0.0) })
    )
}

/** Pay sent straight to savings, investments and bitcoin so far this month. */
fun savedFromPay(config: SalaryConfig, places: List<Place>, monthAnchor: Long): Double {
    val (start, end) = SalarySummary.monthBoundsFromAnchor(monthAnchor)
    return depositTotals(config.paycheckLog.filter { it.payDate in start..end }, places).saved
}
