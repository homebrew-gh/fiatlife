package com.fiatlife.app.data.security

/**
 * The PIN locks the app whenever it's left, which closes any open form. Picking a file or answering
 * Android's own question isn't leaving: [expect] just before those lets the person back in without the
 * PIN for a short while.
 */
object BackSoon {
    private const val WINDOW_MS = 2 * 60_000L
    private var until = 0L

    fun expect(now: Long) { until = now + WINDOW_MS }

    /** On leaving: true when the app should lock now. */
    fun locksOnLeaving(now: Long) = now >= until

    /** On coming back: true when it took too long. Spends the allowance either way. */
    fun locksOnReturn(now: Long): Boolean = (until != 0L && now >= until).also { until = 0L }
}
