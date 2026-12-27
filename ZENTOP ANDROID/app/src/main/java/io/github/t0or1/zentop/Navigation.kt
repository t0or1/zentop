package io.github.t0or1.zentop

import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.*

// Physical coordinates, so the same travel and clipping also work in RTL.
internal fun travel(from: Rect, to: Rect, phase: Float, limit: Float): Rect {
    if (phase >= 1f) return to
    val u = 1 - phase
    val t = 1 - u * u * u * (1 + 3 * phase)
    val stretch = minOf(kotlin.math.abs(to.left - from.left) * .13f, limit) * 2 * t * (1 - t)
    val rect = lerp(from, to, t)
    return rect.copy(left = rect.left - stretch, right = rect.right + stretch)
}

@Composable
private fun movingPill(target: Rect): State<Rect> {
    if (!LocalUpgraded.current) return rememberUpdatedState(target)
    val bounds = remember { mutableStateOf(target) }
    val limit = with(LocalDensity.current) { 24.dp.toPx() }
    LaunchedEffect(target) {
        val start = bounds.value
        if (start != target) animate(0f, 1f, animationSpec = tween(380, easing = LinearEasing)) { t, _ ->
            bounds.value = travel(start, target, t, limit)
        }
    }
    return bounds
}

@Composable
fun TabStrip(tabs: List<String>, page: String, compact: Boolean = false, select: (String) -> Unit) {
    val p = LocalColors.current
    val upgraded = LocalUpgraded.current
    val measure = rememberTextMeasurer()
    val density = LocalDensity.current
    fun Dp.pixels(): Int = with(density) { roundToPx() }
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    val scroll = rememberScrollState()
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val available = constraints.maxWidth
        val labels = remember(measure, density, tabs, available) {
            fun layouts(size: Int) = tabs.map {
                measure.measure(it, TextStyle(fontFamily = inter, fontWeight = FontWeight.Bold,
                    fontSize = size.sp), softWrap = false)
            }
            val large = layouts(12)
            if (compact || (large.maxOf { it.size.width } + 16.dp.pixels()) * tabs.size <= available) large
            else layouts(11)
        }
        val widths = remember(labels, available) {
            val min = labels.map { maxOf(48.dp.pixels(), it.size.width + (if (compact) 22.dp else 8.dp).pixels()) }
            // Prefer equal slots if even the longest label keeps a 2 dp inset at both ends.
            val equal = available >= (min.max() - if (compact) 0 else 4.dp.pixels()) * min.size
            val extra = if (equal) available else (available - min.sum()).coerceAtLeast(0)
            // Divide edges, not individual widths, so rounding never accumulates.
            fun edge(i: Int) = (extra * i + min.size / 2) / min.size
            min.mapIndexed { i, width -> (if (equal) 0 else width) + edge(i + 1) - edge(i) }
        }
        val height = maxOf(48.dp.pixels(), labels.maxOf { it.size.height } + 20.dp.pixels())
        val slots = remember(widths, height, rtl) {
            val total = widths.sum()
            var edge = 0f
            widths.map { w ->
                val x = if (rtl) total - edge - w else edge
                edge += w
                Rect(x, 0f, x + w, height.toFloat())
            }
        }
        val selected = tabs.indexOf(page).coerceAtLeast(0)
        val pill = movingPill(slots[selected])
        Row(Modifier.fillMaxWidth().drawWithContent {
            drawContent()
            val mark = 2.dp.toPx()
            fun edge(left: Boolean) {
                val x = if (left) mark / 2 else size.width - mark / 2
                drawLine(p.accent, Offset(x, center.y - 8.dp.toPx()), Offset(x, center.y + 8.dp.toPx()), mark)
            }
            if (scroll.canScrollBackward) edge(!rtl)
            if (scroll.canScrollForward) edge(rtl)
        }.horizontalScroll(scroll).selectableGroup().drawWithCache {
            val inset = 6.dp.toPx()
            val pad = 1.dp.toPx()
            val clip = Path()
            val shine = if (upgraded) Brush.horizontalGradient(listOf(Color.Transparent,
                p.bg.copy(alpha = .12f), Color.Transparent), endX = 42.dp.toPx()) else null
            val gradient = if (upgraded) Brush.horizontalGradient(listOf(p.accent, lerp(p.accent, p.hot, .28f))) else null
            val origins = labels.mapIndexed { i, layout -> slots[i].center -
                Offset(layout.size.width / 2f, layout.size.height / 2f) }
            onDrawWithContent {
                val rect = pill.value
                clip.reset()
                clip.addRoundRect(RoundRect(Rect(rect.left + pad, inset, rect.right - pad, size.height - inset),
                    CornerRadius(size.height / 2)))
                // Reuse the same glyphs on both sides of the moving edge.
                for (i in labels.indices) drawText(labels[i], p.muted, origins[i])
                clipPath(clip) {
                    if (gradient == null) drawRect(p.accent) else drawRect(gradient)
                    if (shine != null && rect != slots[selected]) {
                        translate(left = rect.center.x - 21.dp.toPx()) { drawRect(shine) }
                    }
                    for (i in labels.indices) if (slots[i].overlaps(rect)) drawText(labels[i], p.bg, origins[i])
                }
                drawContent()
            }
        }) {
            tabs.forEachIndexed { i, tab ->
                Spacer(Modifier.size(with(density) { widths[i].toDp() }, with(density) { height.toDp() })
                    .clip(CircleShape).focusRing(CircleShape)
                    .selectable(i == selected, interactionSource = null, indication = null,
                        role = if (compact) Role.RadioButton else Role.Tab) { select(tab) }
                    .semantics { text = AnnotatedString(tab) })
            }
        }
    }
}
