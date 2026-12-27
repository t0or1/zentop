package io.github.t0or1.zentop

import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import org.junit.Assert.*
import org.junit.Test
import kotlin.random.Random

class MobileDesignTest {
    @Test fun paletteOrderAndContrast() {
        assertEquals(listOf("DEFAULT — GitHub Dark", "EVA-01", "MAGI", "EVA-00", "EVA-02", "PASTEL PINK",
            "Dracula", "Tokyo Night", "Everforest", "Solarized Light", "Catppuccin Latte", "GitHub Light"),
            palettes.map { it.name })
        assertEquals(4, palettes.count { it.light })
        fun check(p: Palette, fg: Color, bg: Color, threshold: Float = 4.5f) {
            val a = fg.luminance() + .05f
            val b = bg.luminance() + .05f
            assertTrue("${p.name} $fg / $bg", maxOf(a, b) / minOf(a, b) >= threshold)
        }
        for (p in palettes) {
            for (bg in listOf(p.bg, p.panel, p.surface, lerp(p.panel, p.accent, .085f))) {
                for (ink in listOf(p.ink, p.muted, p.accent, p.hot)) check(p, ink, bg)
            }
            for (line in listOf(p.accent, p.hot)) check(p, line, p.plot, 3f)
            check(p, p.bg, lerp(p.accent, p.hot, .32f))
        }
    }

    @Test fun travelIsContinuousAndCanReverse() {
        val start = Rect(1f, 0f, 61f, 48f)
        val end = Rect(300f, 0f, 360f, 48f)
        val middle = travel(start, end, .35f, 24f)
        assertTrue(middle.width > start.width && middle.width <= start.width + 24)
        assertEquals(middle, travel(middle, start, 0f, 24f))
        assertEquals(start, travel(middle, start, 1f, 24f))
        assertEquals(end, travel(start, end, 1f, 24f))
    }

    @Test fun usageSelectionPreservesTheOriginalStableSortAndOthers() {
        val random = Random(7)
        for (n in listOf(0, 1, 7, 8, 500)) {
            val apps = List(n) { Usage("com.app$it", "Tool $it", random.nextLong(1, 8), random.nextLong(10)) }
            val snapshot = UsageSnapshot(apps)
            for (q in listOf("", "TooL", "APP1", "9", "absent")) for (recent in listOf(true, false)) {
                val expected = apps.filter { it.label.contains(q, true) || it.pkg.contains(q, true) }
                    .sortedByDescending { if (recent) it.last else it.duration }
                val rows = snapshot.rows(q, recent)
                assertEquals(expected, rows)
                assertEquals(slices(expected.map { Tile(it.label, it.duration) }), usageChart(rows, recent))
            }
        }
    }
}
