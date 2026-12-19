package io.github.t0or1.benchmark

import androidx.benchmark.macro.*
import androidx.benchmark.macro.junit4.MacrobenchmarkRule
import androidx.test.uiautomator.By
import androidx.test.uiautomator.Until
import org.junit.Rule
import org.junit.Test

class DashboardBenchmark {
    @get:Rule val benchmark = MacrobenchmarkRule()
    private val pkg = "io.github.t0or1.zentop.benchmark"

    @Test fun launch() = benchmark.measureRepeated(
        packageName = pkg, metrics = listOf(StartupTimingMetric()),
        iterations = 5, startupMode = StartupMode.COLD,
        setupBlock = { pressHome() }
    ) {
        startActivityAndWait()
        check(device.wait(Until.hasObject(By.text("MEMORY")), 5000))
    }

    @Test fun scroll() = benchmark.measureRepeated(
        packageName = pkg, metrics = listOf(FrameTimingMetric()), iterations = 5,
        setupBlock = { startActivityAndWait() }
    ) {
        val x = device.displayWidth / 2
        val y = device.displayHeight / 4
        device.swipe(x, y * 3, x, y, 24)
        device.waitForIdle()
        device.swipe(x, y, x, y * 3, 24)
        device.waitForIdle()
    }
}
