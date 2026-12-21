package com.fiatlife.app.data.security

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BackSoonTest {
    private val minute = 60_000L

    @Test fun leavingLocksUnlessTheAppAskedForAFile() {
        assertTrue(BackSoon.locksOnLeaving(minute))
        BackSoon.expect(minute)
        assertFalse(BackSoon.locksOnLeaving(minute + 10))
        assertFalse(BackSoon.locksOnReturn(2 * minute))
        // Only that once.
        assertTrue(BackSoon.locksOnLeaving(2 * minute + 10))
        assertFalse(BackSoon.locksOnReturn(2 * minute + 20))
    }

    @Test fun takingTooLongOverAFileLocks() {
        BackSoon.expect(minute)
        assertFalse(BackSoon.locksOnLeaving(minute + 10))
        assertTrue(BackSoon.locksOnReturn(3 * minute))
    }
}
