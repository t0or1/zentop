package io.github.t0or1.zentop

import androidx.activity.ComponentActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import androidx.core.view.drawToBitmap
import org.junit.*
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w390dp-h844dp-xhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ChartTest {
    @get:Rule val ui = createAndroidComposeRule<ComponentActivity>()

    @Test fun uploadAndDownloadShareScaleAndSurviveMissingSamples() {
        val p = palettes[5]
        val rows = listOf(Reading(0, rx = 100, tx = 200), Reading(15000, rx = 250),
            Reading(30000, rx = 200, tx = 400), Reading(60000, rx = 150, tx = 300))
        val lines = listOf(Series(p.accent) { it.rx?.toFloat() }, Series(p.hot) { it.tx?.toFloat() })
        Assert.assertEquals(400f, chartMax(rows, lines))
        Assert.assertEquals(1f, chartMax(listOf(Reading()), lines))
        ui.setContent {
            CompositionLocalProvider(LocalColors provides p, LocalUpgraded provides true) {
                Box(Modifier.fillMaxSize().background(p.bg)) { NetworkChart(rows) }
            }
        }
        ui.runOnIdle {
            val image = ui.activity.window.decorView.drawToBitmap()
            val pixels = IntArray(image.width * image.height)
            image.getPixels(pixels, 0, image.width, 0, 0, image.width, image.height)
            Assert.assertTrue(pixels.count { it == p.hot.toArgb() } > 100)
            Assert.assertTrue(pixels.count { it == p.accent.toArgb() } > 100)
        }
    }

    @Test fun storageAndNetworkPreview() {
        val p = palettes[5]
        val samples = (0..30).map { i ->
            Reading(i * 2000L, rx = 150L + i * 31 % 80, tx = if (i % 7 == 0) 405L else 45L + i * 13 % 70)
        }
        ui.setContent {
            CompositionLocalProvider(LocalColors provides p, LocalUpgraded provides true) {
                Column(Modifier.fillMaxSize().background(p.bg).padding(16.dp)) {
                    StorageSummary(storage(100000000000, 60000000000, 55000000000))
                    Spacer(Modifier.height(12.dp))
                    NetworkPanel(samples.last().rx, samples.last().tx, samples)
                }
            }
        }
        ui.onNodeWithText("40%").assertIsDisplayed()
        ui.onNodeWithText("Reserved").assertIsDisplayed()
        ui.runOnIdle {
            val file = java.io.File("build/reports/previews/storage-network.png")
            file.parentFile?.mkdirs()
            file.outputStream().use {
                ui.activity.window.decorView.drawToBitmap().compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it)
            }
        }
    }

    @Test fun upgradedPillTravelsAndSettlesAfterRetargeting() {
        val tabs = listOf("RESOURCES", "APPS", "PROCESSES", "FILES", "THEMES")
        val page = androidx.compose.runtime.mutableStateOf(tabs.first())
        val p = palettes[5]
        ui.setContent {
            CompositionLocalProvider(LocalColors provides p, LocalUpgraded provides true) {
                Box(Modifier.fillMaxSize().background(p.bg)) {
                    TabStrip(tabs, page.value) { page.value = it }
                }
            }
        }
        ui.waitForIdle()
        fun center(): Double {
            val image = ui.runOnIdle { ui.activity.window.decorView.drawToBitmap() }
            val pixels = IntArray(image.width * image.height)
            image.getPixels(pixels, 0, image.width, 0, 0, image.width, image.height)
            var sum = 0L
            var count = 0
            // Only the moving fill uses raspberry and plum in this fixture.
            for (i in pixels.indices) {
                if (android.graphics.Color.green(pixels[i]) < 100 && android.graphics.Color.red(pixels[i]) > 96) {
                    sum += i % image.width
                    count++
                }
            }
            return sum.toDouble() / count
        }
        fun advance(frames: Int) {
            // With the clock stopped, dispatch Android and Compose invalidations explicitly.
            repeat(frames) {
                ui.runOnUiThread {
                    androidx.compose.runtime.snapshots.Snapshot.sendApplyNotifications()
                    org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
                }
                ui.mainClock.advanceTimeByFrame()
            }
        }
        val start = center()
        ui.mainClock.autoAdvance = false
        ui.onNodeWithText("THEMES").performSemanticsAction(androidx.compose.ui.semantics.SemanticsActions.OnClick)
        advance(12)
        ui.onNodeWithText("THEMES").assertIsSelected()
        val mid = center()
        ui.onNodeWithText("APPS").performSemanticsAction(androidx.compose.ui.semantics.SemanticsActions.OnClick)
        advance(30)
        ui.mainClock.autoAdvance = true
        ui.onNodeWithText("APPS").assertIsSelected()
        val end = center()
        Assert.assertTrue("Pill centers $start $mid $end", start < end && end < mid)
    }
}
