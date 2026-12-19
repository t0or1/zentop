package io.github.t0or1.zentop

import android.content.Context
import android.content.Intent
import androidx.core.net.toUri
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.core.content.edit
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.*
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.core.view.WindowCompat
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent { Dashboard(application as Zentop, this) }
    }
}

fun Context.open(intent: Intent) {
    runCatching { startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }.onFailure {
        Toast.makeText(this, "Unavailable on this device", Toast.LENGTH_SHORT).show()
    }
}

@Composable
fun Dashboard(app: Zentop, activity: MainActivity) {
    var index by remember { mutableIntStateOf(app.prefs.getInt("palette", 0).coerceIn(palettes.indices)) }
    var motion by remember { mutableStateOf(app.prefs.getBoolean("motion", false)) }
    var page by rememberSaveable { mutableStateOf("RESOURCES") }
    var count by remember { mutableIntStateOf(0) }
    var credits by remember { mutableStateOf(false) }
    val p = palettes[index]
    val view = LocalView.current
    SideEffect {
        WindowCompat.getInsetsController(activity.window, view).apply {
            isAppearanceLightStatusBars = p.light
            isAppearanceLightNavigationBars = p.light
        }
    }
    LifecycleStartEffect(Unit) {
        app.visible = true
        if (app.prefs.getBoolean("advanced", false) && app.advanced.reader.value == null &&
            rikka.shizuku.Shizuku.pingBinder() && runCatching {
                rikka.shizuku.Shizuku.checkSelfPermission() == android.content.pm.PackageManager.PERMISSION_GRANTED
            }.getOrDefault(false)) app.advanced.connect()
        onStopOrDispose { app.visible = false; if (!HudService.running.value) app.advanced.close() }
    }
    CompositionLocalProvider(LocalColors provides p, LocalUpgraded provides motion) {
        Column(Modifier.fillMaxSize().background(p.bg).safeDrawingPadding().imePadding()) {
            Row(Modifier.fillMaxWidth().background(if (motion) Brush.horizontalGradient(listOf(p.panel, p.bg))
                    else SolidColor(p.panel)).padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.heightIn(min = 54.dp).clickable {
                    count = (count + 1) % 5
                    if (count == 0) credits = true
                }, contentAlignment = Alignment.CenterStart) {
                    Label("ZENTOP", size = 17, bold = true, spacing = 3f)
                }
                Spacer(Modifier.weight(1f))
                Header(app)
            }
            val tabs = listOf("RESOURCES", "APPS", "PROCESSES", "FILES", "HUD", "THEMES")
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
                for (tab in tabs) {
                    val selected = tab == page
                    Box(Modifier.width(IntrinsicSize.Max).clickable { page = tab }.heightIn(min = 48.dp)) {
                        Label(tab, Modifier.align(Alignment.Center).padding(horizontal = 14.dp),
                            if (selected) p.ink else p.muted, 12, true, spacing = .6f)
                        if (selected) Spacer(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(2.dp).background(p.accent))
                    }
                }
            }
            Rule()
            Box(Modifier.weight(1f).fillMaxWidth().padding(horizontal = 16.dp)) {
                when (page) {
                    "RESOURCES" -> Resources(app)
                    "APPS" -> Apps(app)
                    "PROCESSES" -> Processes(app)
                    "FILES" -> Files(app)
                    "HUD" -> HudSettings(app)
                    "THEMES" -> Themes(index, motion) { i, m ->
                        index = i
                        motion = m
                        app.prefs.edit { putInt("palette", i); putBoolean("motion", m) }
                    }
                }
            }
        }
        if (credits) Credits(app) { credits = false }
    }
}

@Composable
private fun Header(app: Zentop) {
    val frame by app.frames.collectAsStateWithLifecycle()
    val row = frame.now
    val p = LocalColors.current
    if (row.cpu != null) Label("CPU " + percent(row.cpu), color = p.hot, size = 11, bold = true)
    Label("  RAM " + if (row.ram > 0) bytes(row.ram - row.available) else "—", color = p.accent, size = 11, bold = true)
}

@Composable
private fun Themes(index: Int, motion: Boolean, select: (Int, Boolean) -> Unit) {
    val p = LocalColors.current
    Column(Modifier.verticalScroll(rememberScrollState())) {
        Section("RENDERING")
        Controls {
            Choice("Performance", !motion) { select(index, false) }
            Choice("Upgraded", motion) { select(index, true) }
        }
        palettes.forEachIndexed { i, palette ->
            if (i == 0 || palette.light) Section(if (palette.light) "LIGHT" else "DARK")
            Row(Modifier.fillMaxWidth().clickable { select(i, motion) }.padding(vertical = 18.dp),
                verticalAlignment = Alignment.CenterVertically) {
                Canvas(Modifier.size(16.dp)) {
                    drawCircle(p.accent, style = androidx.compose.ui.graphics.drawscope.Stroke(1.5.dp.toPx()))
                    if (index == i) drawCircle(p.accent, 4.dp.toPx())
                }
                Label(palette.name, Modifier.weight(1f).padding(start = 12.dp), bold = index == i)
                for (c in listOf(palette.bg, palette.accent, palette.hot))
                    Spacer(Modifier.padding(start = 4.dp).size(18.dp).background(c).border(1.dp, p.rule))
            }
            Rule()
        }
    }
}

@Composable
private fun Credits(app: Zentop, dismiss: () -> Unit) {
    val profile = "https://steamcommunity.com/id/Tor11_/"
    val p = palettes.last()
    Dialog(onDismissRequest = dismiss) {
        Column(Modifier.background(p.bg).verticalScroll(rememberScrollState()).padding(22.dp),
            horizontalAlignment = Alignment.CenterHorizontally) {
            Label("Made by Tor1", color = p.accent, size = 23, bold = true)
            Image(painterResource(R.drawable.nube), "Nube", Modifier.size(192.dp, 208.dp))
            Label(profile, Modifier.clickable { app.open(Intent(Intent.ACTION_VIEW, profile.toUri())) }
                .padding(vertical = 12.dp), p.hot, 13, lines = 2)
        }
    }
}

@Composable
private fun Resources(app: Zentop) {
    val interval by app.seconds.collectAsStateWithLifecycle()
    val frame by app.frames.collectAsStateWithLifecycle()
    val r = frame.now
    val p = LocalColors.current
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
        Section("MEMORY", "LAST 60 S")
        val used = r.ram - r.available
        Meter("RAM  /  " + bytes(r.ram.takeIf { it > 0 }), bytes(used.takeIf { r.ram > 0 }), if (r.ram > 0) used.toFloat() / r.ram else null, p.accent)
        Timeline(frame.history, p.accent, 100f) { if (it.ram > 0) 100f * (it.ram - it.available) / it.ram else null }
        if (r.cpu != null) {
            Section("CPU", percent(r.cpu))
            Timeline(frame.history, p.hot, 100f) { it.cpu }
        }
        Section("NETWORK", "ALL INTERFACES")
        PairRow("Download", bytes(r.rx) + "/s", p.hot)
        PairRow("Upload", bytes(r.tx) + "/s", p.accent)
        Timeline(frame.history, p.hot) { it.rx?.toFloat() }
        Section("POWER", "BATTERY")
        PairRow("Charge", r.battery?.let { "$it%" } ?: "—", p.hot)
        PairRow("Battery temperature", degrees(r.temp))
        PairRow("Current", r.current?.let { "%.0f mA".format(it / 1000f) } ?: "—")
        PairRow("Thermal status", listOf("Nominal", "Light", "Moderate", "Severe", "Critical", "Emergency", "Shutdown")
            .getOrNull(r.thermal ?: -1) ?: "—")
        if (r.sensors.isNotEmpty()) Section("SENSORS")
        r.sensors.forEach { (name, temp) -> PairRow(name, degrees(temp)) }
        Section("REFRESH")
        Controls { for (s in listOf(1, 2, 5)) Choice("$s s", interval == s) {
            app.seconds.value = s
            app.prefs.edit { putInt("seconds", s) }
        } }
        Hint("Memory is sampled at most every 5 s. Enable Shizuku in Processes for supported CPU and temperature readings.")
    }
}
