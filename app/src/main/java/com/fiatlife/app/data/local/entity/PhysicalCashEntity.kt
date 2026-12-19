package com.fiatlife.app.data.local.entity

import androidx.room.Entity
import androidx.room.PrimaryKey

@Entity(tableName = "physical_cash")
data class PhysicalCashEntity(
    @PrimaryKey
    val id: String,
    val name: String,
    /** Full serialized `PhysicalCash`. */
    val jsonData: String
)
