package com.fiatlife.app.data.server

import com.fiatlife.app.domain.model.FilingStatus
import com.fiatlife.app.domain.model.TaxBrackets
import com.fiatlife.app.domain.model.TaxFigures
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.double
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/** The server's tax figures by year (SCHEMA §2.24). A year this version can't read is left out. */
fun readTaxFigures(answer: JsonObject?): Map<Int, TaxFigures> =
    answer?.get("years")?.jsonArray.orEmpty().mapNotNull { y ->
        runCatching {
            val row = y.jsonObject
            row.getValue("year").jsonPrimitive.int to figures(row.getValue("figures").jsonObject)
        }.getOrNull()
    }.toMap()

private fun figures(f: JsonObject): TaxFigures {
    fun <T> byStatus(o: JsonElement, value: (JsonElement) -> T) = FilingStatus.entries.associateWith { value(o.jsonObject.getValue(it.name)) }
    fun numbers(l: JsonElement) = l.jsonArray.map { it.jsonPrimitive.double }
    return TaxFigures(
        brackets = f["brackets"]?.jsonObject?.let { b -> TaxBrackets(numbers(b.getValue("rates")), byStatus(b.getValue("up_to"), ::numbers)) },
        standardDeduction = f["standard_deduction"]?.let { d -> byStatus(d) { it.jsonPrimitive.double } },
        socialSecurityWageBase = f["social_security_wage_base"]?.jsonPrimitive?.double,
        stateRates = f["state_rates"]?.jsonObject.orEmpty().mapValues { it.value.jsonPrimitive.double }
    )
}
