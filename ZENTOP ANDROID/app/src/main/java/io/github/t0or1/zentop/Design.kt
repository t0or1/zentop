package io.github.t0or1.zentop

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.*
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

import androidx.compose.animation.core.*
import androidx.compose.foundation.interaction.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.drawscope.*

data class Palette(val name: String, val bg: Color, val accent: Color, val hot: Color, val description: String) {
    val light = bg.luminance() > .5
    val ink = if (light) lerp(hot, Color.Black, if (name == "PASTEL PINK") .73f else .86f)
        else lerp(accent, Color.White, .91f)
    val muted = lerp(bg, ink, .77f)
    val panel = if (light) lerp(bg, Color.White, .8f) else lerp(bg, ink, .056f)
    val surface = lerp(bg, ink, .09f)
    val plot = lerp(panel, bg, .52f)
    val rule = lerp(bg, ink, .155f)
    val series by lazy { listOf(accent, hot, lerp(accent, ink, .45f), lerp(hot, ink, .45f),
        lerp(accent, bg, .2f), lerp(hot, bg, .2f), lerp(accent, hot, .5f), muted) }
}

// The first six positions are persisted by earlier releases. Group them only for display.
val palettes = listOf(
    Palette("DEFAULT — GitHub Dark", Color(0xff0C101A), Color(0xff98AEFF), Color(0xff5DE2C6), "Ink blue, periwinkle and seafoam."),
    Palette("EVA-01", Color(0xff181224), Color(0xffC5A2FF), Color(0xffFF95CF), "Aubergine, lavender and rose."),
    Palette("MAGI", Color(0xff18130F), Color(0xffFFBD78), Color(0xffADDE9A), "Espresso, apricot and sage."),
    Palette("EVA-00", Color(0xff081B20), Color(0xff60E1D2), Color(0xff92BAFF), "Deep teal, turquoise and sky blue."),
    Palette("EVA-02", Color(0xff200F1A), Color(0xffFF94A5), Color(0xffFFCF78), "Burgundy, coral and honey."),
    Palette("PASTEL PINK", Color(0xffFFF2F7), Color(0xffA51D59), Color(0xff673598), "Blush, raspberry and plum."),
    Palette("Dracula", Color(0xff191927), Color(0xffC49FFF), Color(0xff50FA7B), "Midnight, lilac and neon green."),
    Palette("Tokyo Night", Color(0xff151622), Color(0xff8BB3FF), Color(0xffFF9E64), "Indigo, cornflower blue and apricot."),
    Palette("Everforest", Color(0xff101F1B), Color(0xffB9DF80), Color(0xffEBA8D1), "Pine, sage and soft pink."),
    Palette("Solarized Light", Color(0xffFDF6E3), Color(0xff00598F), Color(0xff9F3400), "Ivory, deep blue and burnt orange."),
    Palette("Catppuccin Latte", Color(0xffEFF1F5), Color(0xff7026BE), Color(0xff006569), "Pearl gray, violet and petrol."),
    Palette("GitHub Light", Color(0xffF6F8FA), Color(0xff0653B0), Color(0xff004E24), "Cool white, cobalt and forest green."),
)
val LocalColors = staticCompositionLocalOf { palettes.first() }
val LocalUpgraded = staticCompositionLocalOf { false }
internal val inter = FontFamily(Font(R.font.inter), Font(R.font.inter_bold, FontWeight.Bold))

internal val island = RoundedCornerShape(16.dp)

@Composable
internal fun Modifier.panelSurface(tint: Color = LocalColors.current.accent): Modifier {
    val p = LocalColors.current
    if (!LocalUpgraded.current) return background(p.panel, island)
    val brush = remember(p, tint) { Brush.linearGradient(listOf(
        lerp(p.panel, tint, .085f), p.panel, lerp(p.panel, p.hot, .035f))) }
    return background(brush, island).border(1.dp, p.rule, island)
}

@Composable
internal fun Island(content: @Composable ColumnScope.() -> Unit) {
    Column(Modifier.fillMaxWidth().panelSurface().padding(horizontal = 14.dp, vertical = 12.dp),
        content = content)
}

@Composable
internal fun Modifier.focusRing(shape: Shape): Modifier {
    val p = LocalColors.current
    var focused by remember { mutableStateOf(false) }
    return onFocusChanged { focused = it.isFocused }.then(
        if (focused) Modifier.border(2.dp, p.accent, shape) else Modifier)
}

@Composable
internal fun Modifier.press(source: MutableInteractionSource): Modifier {
    val down by source.collectIsPressedAsState()
    if (!LocalUpgraded.current) return if (down) background(LocalColors.current.rule, CircleShape) else this
    val scale = animateFloatAsState(if (down) .94f else 1f, tween(if (down) 85 else 150), label = "Press")
    return graphicsLayer { scaleX = scale.value; scaleY = scale.value }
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
    Row(Modifier.fillMaxWidth().padding(bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Label(text, Modifier.weight(1f), p.accent, 11, true, spacing = .75f, lines = 2)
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
    val source = remember { MutableInteractionSource() }
    val fill = if (LocalUpgraded.current && selected) Modifier.background(
        remember(p) { Brush.horizontalGradient(listOf(p.accent, lerp(p.accent, p.hot, .32f))) }, CircleShape
    ) else Modifier.background(if (selected) p.accent else p.surface, CircleShape)
    Box(Modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp).focusRing(CircleShape)
        .clickable(source, indication = null, role = Role.Button, onClick = action)
        .press(source).padding(vertical = 5.dp).then(fill)
        .padding(horizontal = 13.dp, vertical = 10.dp), contentAlignment = Alignment.Center) {
        Label(label, color = if (selected) p.bg else p.ink, size = 12, bold = true, lines = 2)
    }
}

@Composable
fun Controls(content: @Composable RowScope.() -> Unit) {
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(6.dp), content = content)
}

@Composable
fun PairRow(name: String, value: String, tint: Color = LocalColors.current.ink) {
    Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Label(name, Modifier.weight(1f).padding(end = 4.dp), LocalColors.current.muted, 13, lines = 2)
        Label(value, color = tint, bold = true, size = 13)
    }
    Rule()
}

@Composable
fun Meter(label: String, value: String, fraction: Float?, tint: Color) {
    val p = LocalColors.current
    val target = (fraction ?: 0f).coerceIn(0f, 1f)
    val upgraded = LocalUpgraded.current
    val pos = if (upgraded) remember { mutableFloatStateOf(target) } else null
    if (pos != null) LaunchedEffect(target) {
        val start = pos.floatValue
        if (start != target) animateSample(380) { pos.floatValue = start + (target - start) * it }
    }
    Row(Modifier.fillMaxWidth().padding(bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Label(value, Modifier.weight(1f), tint, 20, true)
        Label(label, color = p.muted, size = 11, bold = true, spacing = .5f)
    }
    Spacer(Modifier.fillMaxWidth().height(6.dp).drawWithCache {
        val fill = if (upgraded) Brush.horizontalGradient(listOf(lerp(tint, p.accent, .32f), tint))
            else SolidColor(tint)
        val radius = CornerRadius(size.height / 2)
        onDrawBehind {
            drawRoundRect(p.rule, cornerRadius = radius)
            val width = size.width * (pos?.floatValue ?: target)
            if (width > 0) drawRoundRect(fill, size = Size(width, size.height), cornerRadius = radius)
        }
    })
    Spacer(Modifier.height(10.dp))
}

// Reuse geometry between frames. Only the draw pass observes progress.
// Sample-driven motion is capped at one update per 33 ms of animation time.
@Composable
internal fun revealProgress(key: Any, duration: Int, initiallyVisible: Boolean = false): State<Float>? {
    if (!LocalUpgraded.current) return null
    val first = remember { key }
    val progress = remember(key) { mutableFloatStateOf(if (initiallyVisible && key == first) 1f else 0f) }
    LaunchedEffect(progress) {
        if (progress.floatValue == 1f) return@LaunchedEffect
        animateSample(duration) { progress.floatValue = it }
    }
    return progress
}

private suspend fun animateSample(duration: Int, update: (Float) -> Unit) {
    var last = 0f
    animate(0f, 1f, animationSpec = tween(duration, easing = LinearEasing)) { t, _ ->
        if (t == 1f || (t - last) * duration >= 33) {
            update(FastOutSlowInEasing.transform(t))
            last = t
        }
    }
}

internal class Series(val color: Color, val value: (Reading) -> Float?)

internal fun chartMax(rows: List<Reading>, series: List<Series>) =
    rows.maxOfOrNull { row -> series.maxOf { it.value(row) ?: 0f } }?.coerceAtLeast(1f) ?: 1f

@Composable
fun Timeline(rows: List<Reading>, color: Color, fixed: Float, value: (Reading) -> Float?) =
    Chart(rows, remember(color, value) { listOf(Series(color, value)) }, fixed)

@Composable
internal fun NetworkChart(rows: List<Reading>) {
    val p = LocalColors.current
    val lines = remember(p) {
        listOf(Series(p.accent) { it.rx?.toFloat() }, Series(p.hot) { it.tx?.toFloat() })
    }
    Chart(rows, lines, chartMax(rows, lines))
}

@Composable
private fun Chart(rows: List<Reading>, lines: List<Series>, maximum: Float) {
    val p = LocalColors.current
    val upgraded = LocalUpgraded.current
    val endAt = rows.lastOrNull()?.at ?: 0L
    val progress = revealProgress(endAt, 360, initiallyVisible = true)
    val step = (endAt - (rows.getOrNull(rows.lastIndex - 1)?.at ?: endAt)).coerceIn(0L, 60000L) / 60000f
    Spacer(Modifier.fillMaxWidth().height(88.dp).clip(RoundedCornerShape(10.dp)).background(p.plot).drawWithCache {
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
                val x = (size.width - inset) * (1 - (endAt - row.at) / 60000f)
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
        val strokes = lines.indices.map { Stroke(1.7.dp.toPx(), pathEffect = if (it == 1) dash else null) }
        val glow = if (upgraded) Stroke(5.dp.toPx()) else null
        val fills = if (upgraded) lines.map {
            Brush.verticalGradient(listOf(it.color.copy(alpha = .22f), Color.Transparent))
        } else null
        onDrawBehind {
            for (i in 1..3) {
                val y = size.height * i / 4
                drawLine(p.rule, Offset(0f, y), Offset(size.width, y))
            }
            val dx = (size.width - inset) * step * (1 - (progress?.value ?: 1f))
            translate(left = dx) {
                paths.forEachIndexed { i, (path, area, dot) ->
                    val color = lines[i].color
                    if (area != null && fills != null && glow != null) {
                        drawPath(area, fills[i])
                        drawPath(path, color.copy(alpha = .13f), style = glow)
                    }
                    drawPath(path, color, style = strokes[i])
                    dot?.let { drawCircle(color, inset, it) }
                }
            }
        }
    })
}

@Composable
fun Breakdown(top: List<Tile>, format: (Long) -> String) {
    if (top.isEmpty()) return
    val p = LocalColors.current
    val sum = top.sumOf { it.size }.toFloat()
    if (sum <= 0) return
    val sweep = revealProgress(top, 480)
    val values = remember(top, format, androidx.compose.ui.platform.LocalConfiguration.current) {
        top.map { format(it.size) }
    }
    @Composable fun Ring() {
        Canvas(Modifier.size(108.dp).padding(8.dp)) {
            var start = -90f
            val stroke = Stroke(13.dp.toPx())
            val angle = 360f * (sweep?.value ?: 1f)
            top.forEachIndexed { i, tile ->
                val span = tile.size / sum * angle
                drawArc(p.series[i], start, (span - 1f).coerceAtLeast(.1f), false, style = stroke)
                start += span
            }
        }
    }
    @Composable fun Legend(modifier: Modifier) {
        Column(modifier) {
            top.forEachIndexed { i, tile ->
                Row(Modifier.padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                    Spacer(Modifier.size(8.dp).background(p.series[i], CircleShape))
                    Label(tile.label, Modifier.weight(1f).padding(horizontal = 6.dp), size = 12, bold = true)
                    Label(values[i], size = 12)
                }
            }
        }
    }
    BoxWithConstraints(Modifier.fillMaxWidth().padding(vertical = 10.dp)) {
        if (maxWidth < 310.dp * LocalDensity.current.fontScale) {
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Ring()
                Legend(Modifier.fillMaxWidth())
            }
        } else {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Ring()
                Legend(Modifier.weight(1f).padding(start = 12.dp))
            }
        }
    }
}
