package com.fiatlife.app.domain.model

import kotlinx.serialization.Serializable

/**
 * Cash held outside a bank (safe, wallet, envelope). Amount only.
 * Mirrors web `lib/physicalCash.ts`; stored under the `fiatlife/cash/<id>` d-tag.
 */
@Serializable
data class PhysicalCash(
    val id: String = "",
    val name: String = "",
    /** Dollars, rounded to cents. */
    val amount: Double = 0.0,
    val notes: String = "",
    val createdAt: Long = 0L,
    val updatedAt: Long = 0L
)

object PhysicalCashAmounts {
    /**
     * Parse a user-entered dollar amount ("1,500.50", "$20").
     * Returns null unless it is a non-negative amount with at most 2 decimals.
     */
    fun parseUsdAmount(input: String): Double? {
        val text = input.trim()
            .replace(Regex("[$,\\s]"), "")
            .replace(Regex("usd$", RegexOption.IGNORE_CASE), "")
        val match = Regex("^(\\d+)(?:\\.(\\d{0,2}))?$").matchEntire(text) ?: return null
        val dollars = match.groupValues[1].toLongOrNull() ?: return null
        val centsText = match.groupValues[2].padEnd(2, '0')
        val cents = centsText.toIntOrNull() ?: return null
        return dollars + cents / 100.0
    }
}
