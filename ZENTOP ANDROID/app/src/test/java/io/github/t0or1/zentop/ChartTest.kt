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
        val p = palettes.last()
        val rows = listOf(Reading(0, rx = 100, tx = 200), Reading(15000, rx = 250),
            Reading(30000, rx = 200, tx = 400), Reading(60000, rx = 150, tx = 300))
        val lines = listOf(Series(p.hot) { it.rx?.toFloat() }, Series(p.accent) { it.tx?.toFloat() })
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
        val p = palettes.last()
        val samples = (0..30).map { i ->
            Reading(i * 2000L, rx = 150L + i * 31 % 80, tx = if (i % 7 == 0) 405L else 45L + i * 13 % 70)
        }
        ui.setContent {
            CompositionLocalProvider(LocalColors provides p, LocalUpgraded provides true) {
                Column(Modifier.fillMaxSize().background(p.bg).padding(16.dp)) {
                    StorageSummary(storage(100000000000, 60000000000, 55000000000))
                    Section("NETWORK")
                    PairRow("↓ Download", bytes(samples.last().rx) + "/s", p.hot)
                    PairRow("↑ Upload", bytes(samples.last().tx) + "/s", p.accent)
                    NetworkChart(samples)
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
}
