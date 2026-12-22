package com.fiatlife.app.domain.model

/** A bill in a list on screen. */
data class BillItem(val bill: Bill) {
    val id: String get() = bill.id
}
