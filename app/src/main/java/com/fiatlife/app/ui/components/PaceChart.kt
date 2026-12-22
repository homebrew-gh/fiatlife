package com.fiatlife.app.ui.components

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.log10
import kotlin.math.pow

/** The step between chart lines for values up to [max]: 1, 2 or 5 times a power of ten, at most four of them. */
internal fun chartStep(max: Double): Double {
    if (max <= 0.0) return 50.0
    val raw = max / 4
    val power = 10.0.pow(floor(log10(raw)))
    return listOf(1.0, 2.0, 5.0, 10.0).map { it * power }.first { it >= raw * 0.999999 }
}

/** A running total by day of the month, over the month before's. */
@Composable
fun PaceChart(soFar: List<Double>, before: List<Double>, description: String, modifier: Modifier = Modifier) {
    val measurer = rememberTextMeasurer()
    val label = MaterialTheme.typography.labelSmall.copy(color = MaterialTheme.colorScheme.onSurfaceVariant)
    val grid = MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.6f)
    val now = MaterialTheme.colorScheme.primary
    val then = MaterialTheme.colorScheme.outline
    val card = MaterialTheme.colorScheme.surfaceContainerLow
    Canvas(modifier.fillMaxWidth().height(160.dp).semantics { contentDescription = description }) {
        val all = soFar + before
        val step = chartStep(all.maxOrNull() ?: 0.0)
        val top = (ceil(((all.maxOrNull() ?: 0.0) / step) - 1e-9) * step).coerceAtLeast(step)
        val bottom = floor((minOf(0.0, all.minOrNull() ?: 0.0)) / step) * step
        val marks = generateSequence(bottom) { it + step }.takeWhile { it <= top + step / 2 }.toList()
        val texts = marks.map { measurer.measure((if (it < 0) "-$" else "$") + "%,d".format(Math.abs(Math.round(it))), label) }
        val left = texts.maxOf { it.size.width } + 8.dp.toPx()
        val textHeight = texts.first().size.height
        val plotTop = textHeight / 2f
        val plotBottom = size.height - textHeight - 6.dp.toPx()
        val right = size.width - 5.dp.toPx()
        val days = maxOf(soFar.size, before.size, 28)
        fun x(i: Int) = left + (right - left) * i / (days - 1)
        fun y(v: Double) = (plotBottom - (plotBottom - plotTop) * (v - bottom) / (top - bottom)).toFloat()

        marks.forEachIndexed { i, v ->
            drawLine(grid, Offset(left, y(v)), Offset(right, y(v)), 1.dp.toPx())
            drawText(texts[i], topLeft = Offset(left - 8.dp.toPx() - texts[i].size.width, y(v) - textHeight / 2f))
        }
        for (day in listOf(1, 8, 15, 22, 29)) if (day <= days) {
            val t = measurer.measure("$day", label)
            drawText(t, topLeft = Offset((x(day - 1) - t.size.width / 2f).coerceAtMost(size.width - t.size.width), size.height - textHeight))
        }
        fun line(values: List<Double>, color: Color) {
            if (values.isEmpty()) return
            val path = Path().apply { values.forEachIndexed { i, v -> if (i == 0) moveTo(x(i), y(v)) else lineTo(x(i), y(v)) } }
            drawPath(path, color, style = Stroke(2.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
        line(before, then)
        line(soFar, now)
        soFar.lastOrNull()?.let {
            val at = Offset(x(soFar.size - 1), y(it))
            drawCircle(card, 6.dp.toPx(), at)
            drawCircle(now, 4.dp.toPx(), at)
        }
    }
}
