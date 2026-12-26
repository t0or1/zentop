package io.github.t0or1.zentop

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

data class Palette(val name: String, val bg: Color, val accent: Color, val hot: Color) {
    val light = bg.luminance() > .5
    val ink = if (light) Color(0xff201528) else Color(0xfff4f5fc)
    val muted = lerp(bg, ink, .67f)
    val panel = lerp(bg, accent, .075f)
    val rule = lerp(bg, accent, .23f)
}
val palettes = listOf(
    Palette("DEFAULT", Color(0xff0d1117), Color(0xffac94ff), Color(0xff55d9bd)),
    Palette("EVA-01", Color(0xff150e27), Color(0xffb78aff), Color(0xffa4f566)),
    Palette("MAGI", Color(0xff100d09), Color(0xffffbf46), Color(0xffff8056)),
    Palette("EVA-00", Color(0xff0b1c30), Color(0xffffab5f), Color(0xff72d5ff)),
    Palette("EVA-02", Color(0xff240f16), Color(0xffff7869), Color(0xffffd077)),
    Palette("PASTEL PINK", Color(0xfffff2f7), Color(0xffb32362), Color(0xff7040a0))
)
val LocalColors = staticCompositionLocalOf { palettes.first() }
val LocalUpgraded = staticCompositionLocalOf { false }
private val inter = FontFamily(Font(R.font.inter), Font(R.font.inter_bold, FontWeight.Bold))

@Composable
fun Modifier.panelSurface(tint: Color): Modifier {
    val p = LocalColors.current
    if (!LocalUpgraded.current) return background(p.panel)
    val shape = RoundedCornerShape(10.dp)
    return background(Brush.linearGradient(listOf(lerp(p.bg, tint, .15f), p.panel)), shape)
        .border(1.dp, tint.copy(alpha = .24f), shape)
}

@Composable
fun TabStrip(tabs: List<String>, page: String, select: (String) -> Unit) {
    val p = LocalColors.current
    val upgraded = LocalUpgraded.current
    val measure = rememberTextMeasurer()
    val density = LocalDensity.current
    val minimum = remember(measure, density, tabs) {
        val style = TextStyle(fontFamily = inter, fontWeight = FontWeight.Bold, fontSize = 11.sp)
        with(density) {
            tabs.map { maxOf(48.dp.roundToPx(), measure.measure(it, style).size.width + 4.dp.roundToPx()) }
        }
    }
    val scroll = rememberScrollState()
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val available = constraints.maxWidth
        val widest = minimum.max() * tabs.size
        val fontSize = if (available >= widest * 1.15f) 12 else 11
        // Preserve equal slots where possible. Split leftover pixels without rounding past the edge.
        val widths = remember(available, minimum) {
            val equal = available >= widest
            val extra = if (equal) available else (available - minimum.sum()).coerceAtLeast(0)
            minimum.mapIndexed { i, width ->
                (if (equal) 0 else width) + extra / tabs.size + if (i < extra % tabs.size) 1 else 0
            }
        }
        Row(Modifier.fillMaxWidth().drawWithContent {
            drawContent()
            val mark = 2.dp.toPx()
            val middle = size.height / 2f
            fun edge(x: Float) {
                drawLine(p.accent, Offset(x, middle - 8.dp.toPx()), Offset(x, middle + 8.dp.toPx()), mark)
            }
            if (scroll.canScrollBackward) edge(mark / 2)
            if (scroll.canScrollForward) edge(size.width - mark / 2)
        }.horizontalScroll(scroll).selectableGroup()) {
            for ((index, tab) in tabs.withIndex()) {
                val width = with(density) { widths[index].toDp() }
                val selected = tab == page
                val highlight = if (selected && upgraded) Modifier.background(
                    Brush.verticalGradient(listOf(Color.Transparent, p.accent.copy(alpha = .17f)))
                ) else Modifier
                Box(Modifier.width(width).heightIn(min = 48.dp).then(highlight)
                    .selectable(selected, role = Role.Tab) { select(tab) }, contentAlignment = Alignment.Center) {
                    Label(tab, color = if (selected) p.ink else p.muted, size = fontSize, bold = true)
                    if (selected) {
                        val line = if (upgraded) Modifier.background(Brush.horizontalGradient(listOf(p.accent, p.hot)))
                            else Modifier.background(p.accent)
                        Spacer(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(2.dp).then(line))
                    }
                }
            }
        }
    }
}

@Composable
fun Label(value: String, modifier: Modifier = Modifier, color: Color = LocalColors.current.ink,
          size: Int = 14, bold: Boolean = false, lines: Int = 1, spacing: Float = 0f) {
    Text(value, modifier, color, style = TextStyle(fontFamily = inter, fontFeatureSettings = "tnum",
        fontSize = size.sp, lineHeight = (size * 1.32).sp, letterSpacing = spacing.sp,
        fontWeight = if (bold) FontWeight.Bold else FontWeight.Normal),
        maxLines = lines, overflow = TextOverflow.Ellipsis)
}

@Composable
fun Section(text: String, note: String = "") {
    val p = LocalColors.current
    Row(Modifier.fillMaxWidth().padding(top = 18.dp, bottom = 9.dp), verticalAlignment = Alignment.CenterVertically) {
        Label(text, Modifier.weight(1f), p.accent, 11, true, spacing = 1.3f)
        if (note.isNotEmpty()) Label(note, color = p.muted, size = 11)
    }
}

@Composable
fun Hint(text: String) = Label(text, Modifier.padding(vertical = 8.dp), LocalColors.current.muted, 13, lines = 10)

@Composable
fun Rule() = Spacer(Modifier.fillMaxWidth().height(1.dp).background(LocalColors.current.rule))

@Composable
fun Choice(label: String, selected: Boolean = false, action: () -> Unit) {
    val p = LocalColors.current
    val motion = LocalUpgraded.current
    val shape = RoundedCornerShape(if (motion) 8.dp else 4.dp)
    val fill = if (motion && selected) Modifier.background(
        Brush.horizontalGradient(listOf(p.accent, lerp(p.accent, p.hot, .55f))), shape
    ) else Modifier.background(if (selected) p.accent else p.panel, shape)
    Box(Modifier.heightIn(min = 48.dp).clickable(onClick = action).padding(end = 6.dp, top = 5.dp, bottom = 5.dp)
        .then(fill)
        .padding(horizontal = 12.dp, vertical = 10.dp), contentAlignment = Alignment.Center) {
        Label(label, color = if (selected) p.bg else p.ink, size = 12, bold = true)
    }
}

@Composable
fun Controls(content: @Composable RowScope.() -> Unit) {
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), content = content)
}

@Composable
fun PairRow(name: String, value: String, tint: Color = LocalColors.current.ink) {
    Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Label(name, Modifier.weight(1f), LocalColors.current.muted, 13)
        Label(value, color = tint, bold = true, size = 13)
    }
    Rule()
}

@Composable
fun Meter(label: String, value: String, fraction: Float?, tint: Color) {
    val p = LocalColors.current
    val target = (fraction ?: 0f).coerceIn(0f, 1f)
    val pos = if (LocalUpgraded.current) animateFloatAsState(target, tween(350), label = label).value else target
    Column(Modifier.fillMaxWidth().panelSurface(tint).padding(14.dp)) {
        Label(label, color = p.muted, size = 11, bold = true, spacing = 1f)
        Label(value, Modifier.padding(vertical = 7.dp), tint, 20, true)
        Box(Modifier.fillMaxWidth().height(4.dp).background(p.rule)) {
            val fill = if (LocalUpgraded.current) Modifier.background(
                Brush.horizontalGradient(listOf(p.accent, p.hot))
            ) else Modifier.background(tint)
            Box(Modifier.fillMaxWidth(pos).fillMaxHeight().then(fill))
        }
    }
}

internal class Series(val color: Color, val value: (Reading) -> Float?)

internal fun chartMax(rows: List<Reading>, series: List<Series>) =
    rows.maxOfOrNull { row -> series.maxOf { it.value(row) ?: 0f } }?.coerceAtLeast(1f) ?: 1f

@Composable
fun Timeline(rows: List<Reading>, color: Color, fixed: Float, value: (Reading) -> Float?) =
    Chart(rows, listOf(Series(color, value)), fixed)

@Composable
internal fun NetworkChart(rows: List<Reading>) {
    val p = LocalColors.current
    val lines = remember(p) {
        listOf(Series(p.hot) { it.rx?.toFloat() }, Series(p.accent) { it.tx?.toFloat() })
    }
    Chart(rows, lines, chartMax(rows, lines))
}

@Composable
private fun Chart(rows: List<Reading>, lines: List<Series>, maximum: Float) {
    val p = LocalColors.current
    val upgraded = LocalUpgraded.current
    Spacer(Modifier.fillMaxWidth().height(90.dp).background(p.panel).drawWithCache {
        val end = rows.lastOrNull()?.at ?: 0L
        val inset = 3.dp.toPx()
        val paths = lines.map { line ->
            val path = Path()
            val area = if (upgraded) Path() else null
            var previous: Offset? = null
            fun endSegment() {
                previous?.let { area?.lineTo(it.x, size.height); area?.close() }
                previous = null
            }
            for (row in rows) {
                val v = line.value(row)
                if (v == null) { endSegment(); continue }
                val x = (size.width - inset) * (1 - (end - row.at) / 60000f)
                val y = inset + (size.height - 2 * inset) * (1 - (v / maximum).coerceIn(0f, 1f))
                val prev = previous
                if (prev == null) {
                    path.moveTo(x, y)
                    area?.moveTo(x, size.height)
                    area?.lineTo(x, y)
                } else if (upgraded) {
                    val mid = (prev.x + x) / 2
                    path.cubicTo(mid, prev.y, mid, y, x, y)
                    area?.cubicTo(mid, prev.y, mid, y, x, y)
                } else path.lineTo(x, y)
                previous = Offset(x, y)
            }
            val dot = previous
            endSegment()
            Triple(path, area, dot)
        }
        val dash = if (lines.size > 1) PathEffect.dashPathEffect(floatArrayOf(6.dp.toPx(), 4.dp.toPx())) else null
        onDrawBehind {
            for (i in 1..3) {
                val y = size.height * i / 4
                drawLine(p.rule, Offset(0f, y), Offset(size.width, y))
            }
            paths.forEachIndexed { i, (path, area, dot) ->
                val color = lines[i].color
                if (area != null) {
                    drawPath(area, Brush.verticalGradient(listOf(color.copy(alpha = .28f), Color.Transparent)))
                    drawPath(path, color.copy(alpha = .13f), style = Stroke(5.dp.toPx()))
                }
                drawPath(path, color, style = Stroke(1.7.dp.toPx(), pathEffect = if (i == 1) dash else null))
                dot?.let { drawCircle(color, 3.dp.toPx(), it) }
            }
        }
    })
}

@Composable
fun Breakdown(top: List<Tile>, format: (Long) -> String) {
    val p = LocalColors.current
    if (top.isEmpty()) return
    val sum = top.sumOf { it.size }.toFloat()
    val colors = top.indices.map { lerp(p.accent, p.hot, it.toFloat() / (top.size - 1).coerceAtLeast(1)) }
    Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Canvas(Modifier.size(108.dp).padding(8.dp)) {
            var start = -90f
            top.forEachIndexed { i, tile ->
                val span = tile.size / sum * 360f
                drawArc(colors[i], start, (span - 1f).coerceAtLeast(.1f), false, style = Stroke(13.dp.toPx()))
                start += span
            }
        }
        Column(Modifier.weight(1f).padding(start = 16.dp)) {
            top.forEachIndexed { i, tile ->
                Row(Modifier.padding(vertical = 2.dp)) {
                    Label(tile.label, Modifier.weight(1f), colors[i], 12, true)
                    Label(format(tile.size), size = 12)
                }
            }
        }
    }
}
