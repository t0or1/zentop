package io.github.t0or1.zentop

import androidx.compose.ui.test.*
import androidx.core.view.drawToBitmap
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import org.junit.*
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w390dp-h844dp-xhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class DashboardTest {
    @get:Rule val ui = createAndroidComposeRule<MainActivity>()

    private fun capture(name: String) {
        ui.waitForIdle()
        ui.runOnIdle {
            val file = java.io.File("build/reports/previews/$name.png")
            file.parentFile?.mkdirs()
            file.outputStream().use {
                ui.activity.window.decorView.drawToBitmap().compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it)
            }
        }
    }

    private fun tab(text: String) = ui.onNodeWithText(text).performScrollTo().performClick()

    @Test fun tabsFillTheRowEvenly() {
        val names = listOf("RESOURCES", "APPS", "PROCESSES", "FILES", "THEMES")
        val tabs = names.map { ui.onNodeWithText(it).assertIsDisplayed().fetchSemanticsNode().boundsInRoot }
        val width = (tabs.last().right - tabs.first().left) / names.size
        Assert.assertEquals(tabs.first().left, ui.onRoot().fetchSemanticsNode().boundsInRoot.width - tabs.last().right, 1f)
        tabs.forEachIndexed { i, tab ->
            Assert.assertEquals(width, tab.width, 1f)
            Assert.assertEquals(tabs.first().left + i * width, tab.left, 1f)
        }
    }

    @Test @Config(sdk = [35], qualifiers = "w320dp-h640dp-xhdpi")
    fun narrowStripFitsWithoutScrolling() {
        val right = ui.onRoot().fetchSemanticsNode().boundsInRoot.right
        val names = listOf("RESOURCES", "APPS", "PROCESSES", "FILES", "THEMES")
        for (name in names) {
            val tab = ui.onNodeWithText(name).assertIsDisplayed()
            tab.assertWidthIsAtLeast(androidx.compose.ui.unit.Dp(48f))
            Assert.assertTrue(tab.fetchSemanticsNode().boundsInRoot.right <= right)
        }
        ui.onNodeWithText("THEMES").performClick()
        ui.onNodeWithText("RENDERING").assertIsDisplayed()
        capture("compact-tabs")
        ui.onNodeWithText("RESOURCES").performClick()
        ui.onNodeWithText("MEMORY").assertIsDisplayed()
    }

    @Test @Config(sdk = [35], qualifiers = "w320dp-h640dp-xhdpi", fontScale = 1.6f)
    fun narrowStripKeepsBothEndsReachable() {
        tab("THEMES")
        ui.onNodeWithText("RENDERING").assertIsDisplayed()
        capture("large")
        tab("RESOURCES")
        ui.onNodeWithText("MEMORY").assertIsDisplayed()
    }

    @Test fun resolvesApplicationLabelAndKeepsUnknownPackages() {
        val context = ui.activity
        val other = android.content.pm.PackageInfo().apply {
            packageName = "com.example.notes"
            applicationInfo = android.content.pm.ApplicationInfo().apply {
                packageName = "com.example.notes"
                nonLocalizedLabel = "Pocket Notes"
            }
        }
        org.robolectric.Shadows.shadowOf(context.packageManager).installPackage(other)
        Assert.assertEquals("Pocket Notes", context.packageManager.usageLabel(other.packageName))
        Assert.assertEquals("unavailable.test", context.packageManager.usageLabel("unavailable.test"))
    }

    @Test fun navigationWithoutPermissions() {
        val app = ui.activity.application
        org.robolectric.Shadows.shadowOf(app.getSystemService(android.app.AppOpsManager::class.java)).setMode(
            android.app.AppOpsManager.OPSTR_GET_USAGE_STATS, android.os.Process.myUid(),
            app.packageName, android.app.AppOpsManager.MODE_IGNORED)
        ui.onNodeWithText("MEMORY").assertIsDisplayed()
        tab("APPS")
        ui.onNodeWithText("Open usage access").assertIsDisplayed()
        capture("apps")
        tab("PROCESSES")
        ui.onNodeWithText("Connect Shizuku").performClick()
        ui.onNodeWithText("Start Shizuku first").assertIsDisplayed()
        capture("connection")
        tab("FILES")
        ui.onNodeWithText("Manage storage").assertIsDisplayed()
        capture("files")
        ui.onNodeWithText("Choose folder").performScrollTo().assertIsDisplayed()
        ui.onNodeWithText("HUD").assertDoesNotExist()
        tab("THEMES")
        ui.onNodeWithText("RENDERING").assertIsDisplayed()
    }

    @Test fun noOverlayPermissionsOrService() {
        val app = ui.activity.application
        val info = app.packageManager.getPackageInfo(app.packageName,
            android.content.pm.PackageManager.GET_PERMISSIONS or android.content.pm.PackageManager.GET_SERVICES)
        val removed = setOf("SYSTEM_ALERT_WINDOW", "POST_NOTIFICATIONS", "FOREGROUND_SERVICE",
            "FOREGROUND_SERVICE_SPECIAL_USE").map { "android.permission.$it" }
        Assert.assertTrue(info.requestedPermissions.orEmpty().none { it in removed })
        Assert.assertTrue(info.services.orEmpty().none { it.name.endsWith(".HudService") })
    }

    @Test fun thermalReadingsFollowResourcesWithoutLosingHistory() {
        val app = ui.activity.application as Zentop
        val readings = java.util.concurrent.atomic.AtomicInteger()
        ui.runOnIdle {
            app.advanced.reader.value = object : IReader.Stub() {
                override fun destroy() = Unit
                override fun sample(listProcesses: Boolean, readSensors: Boolean): String {
                    if (!readSensors) return ""
                    readings.incrementAndGet()
                    return "T\tTest Sensor\t42000\n"
                }
            }
        }
        fun awaitFrame(test: (Frame) -> Boolean) {
            ui.waitUntil(10000) {
                org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
                test(app.frames.value)
            }
        }
        awaitFrame { it.now.sensors["Test Sensor"] == 42f }
        tab("THEMES")
        awaitFrame { it.now.sensors.isEmpty() && it.history.any { row -> row.sensors.isNotEmpty() } }
        Assert.assertFalse(app.resourcesVisible.value)
        val before = readings.get()
        tab("RESOURCES")
        awaitFrame { it.now.sensors["Test Sensor"] == 42f && readings.get() > before }
        Assert.assertTrue(app.resourcesVisible.value)
    }

    @Test fun processReaderPauseAndDisconnect() {
        val app = ui.activity.application as Zentop
        tab("PROCESSES")
        ui.runOnIdle {
            app.advanced.state.value = "ON"
            app.advanced.reader.value = object : IReader.Stub() {
                override fun destroy() = Unit
                override fun sample(listProcesses: Boolean, readSensors: Boolean) = if (listProcesses)
                    "P\t321\t90\tExample\tS\t8388608\t19\n" else ""
            }
        }
        ui.onNodeWithText("Pause").assertIsDisplayed()
        ui.waitForIdle()
        Assert.assertTrue("Process sampling requested", app.processes.value)
        ui.waitUntil(10000) {
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
            app.frames.value.tasks.isNotEmpty()
        }
        ui.onNodeWithText("Example").assertIsDisplayed()
        ui.onNodeWithText("Pause").performClick()
        ui.onNodeWithText("Resume").assertIsDisplayed()
        ui.onNodeWithText("RAM").performClick()
        ui.onNode(hasSetTextAction()).performTextInput("absent")
        ui.onNodeWithText("Clear search").performClick()
        ui.onNodeWithText("Resume").assertIsDisplayed()
        capture("processes")
        Assert.assertFalse(app.processes.value)
        ui.onNodeWithText("Example").performClick()
        ui.onNodeWithText("321").assertExists()
        ui.onNodeWithText("Close").performClick()
        ui.runOnIdle { app.advanced.close("Disconnected") }
        ui.onNodeWithText("Connect Shizuku").assertIsDisplayed()
        ui.onNodeWithText("Example").assertDoesNotExist()
    }

    @Test fun themeAndFiveTaps() {
        capture("resources")
        tab("THEMES")
        ui.onNodeWithText("Upgraded").performClick()
        tab("LIGHT")
        ui.onNodeWithText("PASTEL PINK").performScrollTo().performClick()
        val app = ui.activity.application as Zentop
        ui.waitForIdle()
        Assert.assertEquals(5, app.prefs.getInt("palette", -1))
        Assert.assertTrue(app.prefs.getBoolean("motion", false))
        capture("themes")
        repeat(4) { ui.onNodeWithText("ZENTOP").performClick() }
        ui.onNodeWithText("Made by Tor1").assertDoesNotExist()
        ui.onNodeWithText("ZENTOP").performClick()
        ui.onNodeWithText("Made by Tor1").assertIsDisplayed()
        ui.onNodeWithContentDescription("Nube").assertIsDisplayed()
        ui.onNodeWithText("https://steamcommunity.com/id/Tor11_/").assertExists()
    }

    @Test @Config(sdk = [29], qualifiers = "w740dp-h360dp-land-xhdpi")
    fun landscapeAndroidTen() {
        ui.onNodeWithText("MEMORY").assertIsDisplayed()
        tab("THEMES")
        ui.onNodeWithText("EVA-02").performScrollTo().assertIsDisplayed()
        tab("RESOURCES")
        ui.onNode(hasScrollToIndexAction()).performScrollToNode(hasText("Memory is sampled", substring = true))
        ui.onNodeWithText("5 s").assertIsDisplayed().performClick()
        ui.waitForIdle()
        Assert.assertEquals(5, (ui.activity.application as Zentop).seconds.value)
    }
}
