package io.github.t0or1.zentop

import android.content.Intent
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowSettings

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class HudTest {
    @Test fun permissionIsRequired() {
        ShadowSettings.setCanDrawOverlays(false)
        val controller = Robolectric.buildService(HudService::class.java).create()
        controller.get().onStartCommand(Intent(), 0, 1)
        assertFalse(HudService.running.value)
        controller.destroy()
    }

    @Test fun overlayStartsAndReleasesWindow() {
        ShadowSettings.setCanDrawOverlays(true)
        val controller = Robolectric.buildService(HudService::class.java).create()
        try {
            controller.get().onStartCommand(Intent(), 0, 1)
            assertTrue(HudService.running.value)
            controller.get().onStartCommand(Intent("STOP"), 0, 2)
            assertTrue(org.robolectric.Shadows.shadowOf(controller.get()).isStoppedBySelf)
        } finally {
            controller.destroy()
            ShadowSettings.setCanDrawOverlays(false)
        }
        assertFalse(HudService.running.value)
    }
}
