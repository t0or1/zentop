package io.github.t0or1.zentop

import android.content.Context
import androidx.compose.animation.core.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.Role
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
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.LocalDensity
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
    val tabs = remember { listOf("RESOURCES", "APPS", "PROCESSES", "FILES", "THEMES") }
    var selection by rememberSaveable { mutableStateOf(tabs.first()) }
    val page = selection.takeIf { it in tabs } ?: tabs.first()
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
        if (app.prefs.getBoolean("advanced", false) && app.advanced.reader.value == null &&
            rikka.shizuku.Shizuku.pingBinder() && runCatching {
                rikka.shizuku.Shizuku.checkSelfPermission() == android.content.pm.PackageManager.PERMISSION_GRANTED
            }.getOrDefault(false)) app.advanced.connect()
        onStopOrDispose { app.advanced.close() }
    }
    CompositionLocalProvider(LocalColors provides p, LocalUpgraded provides motion) {
        Column(Modifier.fillMaxSize().background(p.bg).safeDrawingPadding().imePadding()) {
            val width = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.width.toDp() }
            val margin = if (width < 360.dp) 0.dp else 8.dp
            Column(Modifier.padding(top = 6.dp, start = margin, end = margin).fillMaxWidth()
                .panelSurface().padding(horizontal = margin / 2)) {
                Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.heightIn(min = 48.dp).clip(CircleShape).clickable {
                        count = (count + 1) % 5
                        if (count == 0) credits = true
                    }, contentAlignment = Alignment.CenterStart) {
                        Label("ZENTOP", size = 16, bold = true, spacing = 2f)
                    }
                    Spacer(Modifier.weight(1f))
                    Header(app)
                }
                TabStrip(tabs, page) { selection = it }
            }
            // Dispose the outgoing page immediately, including its sampler and permission callbacks.
            val entry = if (motion) remember(page) { Animatable(0f) } else null
            if (entry != null) LaunchedEffect(entry) { entry.animateTo(1f, tween(280)) }
            val reveal = if (entry == null) Modifier else Modifier.graphicsLayer { alpha = entry.value }
            Box(Modifier.weight(1f).fillMaxWidth().padding(horizontal = 10.dp).padding(top = 10.dp).then(reveal)) {
                when (page) {
                    "RESOURCES" -> Resources(app)
                    "APPS" -> Apps(app)
                    "PROCESSES" -> Processes(app)
                    "FILES" -> Files(app)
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

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Header(app: Zentop) {
    val frame = app.frames.collectAsStateWithLifecycle()
    val cpu by remember { derivedStateOf { frame.value.now.cpu } }
    val used by remember { derivedStateOf {
        val row = frame.value.now
        if (row.ram > 0) row.ram - row.available else null
    } }
    val p = LocalColors.current
    @Composable fun Badge(text: String, color: Color) {
        Label(text, Modifier.background(p.surface, CircleShape).padding(horizontal = 9.dp, vertical = 6.dp),
            color, 11, true)
    }
    Column(horizontalAlignment = Alignment.End, modifier = Modifier.widthIn(max = 240.dp)) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            if (cpu != null) Badge("CPU " + percent(cpu), p.accent)
            Badge("RAM " + bytes(used), p.hot)
        }
    }
}

@Composable
private fun Themes(index: Int, motion: Boolean, select: (Int, Boolean) -> Unit) {
    val p = LocalColors.current
    var light by rememberSaveable { mutableStateOf(p.light) }
    Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Island {
            Section("RENDERING")
            TabStrip(listOf("Performance", "Upgraded"), if (motion) "Upgraded" else "Performance", true) {
                select(index, it == "Upgraded")
            }
        }
        TabStrip(listOf("DARK", "LIGHT"), if (light) "LIGHT" else "DARK") { light = it == "LIGHT" }
        val entry = if (motion) remember(light) { Animatable(0f) } else null
        if (entry != null) LaunchedEffect(entry) { entry.animateTo(1f, tween(320)) }
        val slide = if (entry == null) Modifier else Modifier.graphicsLayer {
            translationX = (1 - entry.value) * 24.dp.toPx() * if (light) 1 else -1
            alpha = entry.value
        }
        Column(Modifier.selectableGroup().then(slide), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            palettes.forEachIndexed { i, palette ->
                if (palette.light == light) ThemeRow(palette, index == i) { select(i, motion) }
            }
        }
    }
}

@Composable
private fun ThemeRow(palette: Palette, selected: Boolean, choose: () -> Unit) {
    val p = LocalColors.current
    val flash = if (selected && LocalUpgraded.current) remember { Animatable(0f) } else null
    if (flash != null) LaunchedEffect(flash) {
        flash.animateTo(1f, tween(160))
        flash.animateTo(0f, tween(320))
    }
    val border = if (selected) Modifier.border(1.dp, p.accent, island) else Modifier
    Row(Modifier.fillMaxWidth().clip(island).panelSurface().then(border).focusRing(island)
        .selectable(selected, role = Role.RadioButton, onClick = choose).drawBehind {
            if (selected) {
                val strength = flash?.value ?: 0f
                drawRect(p.accent.copy(alpha = .06f + .12f * strength))
                drawRect(p.accent, size = size.copy(width = (3 + 5 * strength).dp.toPx()))
            }
        }.heightIn(min = 56.dp).padding(horizontal = 14.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Canvas(Modifier.size(16.dp)) {
            drawCircle(if (selected) p.accent else p.muted, style = Stroke(1.5.dp.toPx()))
            if (selected) drawCircle(p.accent, 4.dp.toPx())
        }
        Column(Modifier.weight(1f).padding(horizontal = 10.dp)) {
            Label(palette.name, bold = selected, lines = 3)
            Label(palette.description, color = p.muted, size = 11, lines = 3)
        }
        for (c in listOf(palette.bg, palette.accent, palette.hot))
            Spacer(Modifier.padding(start = 4.dp).size(18.dp).background(c, CircleShape)
                .border(1.dp, p.ink.copy(alpha = .22f), CircleShape))
    }
}

@Composable
private fun Credits(app: Zentop, dismiss: () -> Unit) {
    val profile = "https://steamcommunity.com/id/Tor11_/"
    val p = palettes.first { it.name == "PASTEL PINK" }
    Dialog(onDismissRequest = dismiss) {
        Column(Modifier.background(p.bg, island).verticalScroll(rememberScrollState()).padding(22.dp),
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
    LifecycleStartEffect(app) {
        app.resourcesVisible.value = true
        onStopOrDispose { app.resourcesVisible.value = false }
    }
    val interval by app.seconds.collectAsStateWithLifecycle()
    val frame by app.frames.collectAsStateWithLifecycle()
    val r = frame.now
    val p = LocalColors.current
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 20.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp)) {
        item("memory") {
            Island {
                Section("MEMORY", "LAST 60 S")
                val used = r.ram - r.available
                Meter("RAM  /  " + bytes(r.ram.takeIf { it > 0 }), bytes(used.takeIf { r.ram > 0 }),
                    if (r.ram > 0) used.toFloat() / r.ram else null, p.hot)
                Timeline(frame.history, p.hot, 100f) { if (it.ram > 0) 100f * (it.ram - it.available) / it.ram else null }
            }
        }
        if (r.cpu != null) item("cpu") {
            Island {
                Section("CPU", percent(r.cpu))
                Timeline(frame.history, p.accent, 100f) { it.cpu }
            }
        }
        item("network") { NetworkPanel(r.rx, r.tx, frame.history) }
        item("power") { PowerPanel(r.battery, r.temp, r.current, r.thermal) }
        if (r.sensors.isNotEmpty()) item("sensors") {
            Island {
                Section("SENSORS")
                r.sensors.forEach { (name, temp) -> PairRow(name, degrees(temp)) }
            }
        }
        item("refresh") { RefreshPanel(app, interval) }
    }
}

@Composable
internal fun NetworkPanel(rx: Long?, tx: Long?, history: List<Reading>) {
    Island {
        Section("NETWORK", "ALL INTERFACES")
        NetworkRate("↓ Download", rx, false)
        NetworkRate("↑ Upload", tx, true)
        Spacer(Modifier.height(8.dp))
        NetworkChart(history)
    }
}

@Composable
private fun NetworkRate(name: String, rate: Long?, upload: Boolean) {
    val p = LocalColors.current
    val color = if (upload) p.hot else p.accent
    Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Canvas(Modifier.size(24.dp, 4.dp)) {
            if (upload) for (i in 0..2) {
                val x = i * 9.dp.toPx()
                drawLine(color, center.copy(x = x), center.copy(x = x + 6.dp.toPx()), 2.dp.toPx())
            } else drawLine(color, center.copy(x = 0f), center.copy(x = size.width), 2.dp.toPx())
        }
        Label(name, Modifier.weight(1f).padding(start = 8.dp), p.muted, 13, lines = 2)
        Label(rate?.let { bytes(it) + "/s" } ?: "—", color = color, size = 13, bold = true)
    }
    Rule()
}

@Composable
private fun PowerPanel(battery: Int?, temp: Float?, current: Int?, thermal: Int?) {
    Island {
        Section("POWER", "BATTERY")
        PairRow("Charge", battery?.let { "$it%" } ?: "—", LocalColors.current.hot)
        PairRow("Battery temperature", degrees(temp))
        PairRow("Current", current?.let { "%.0f mA".format(it / 1000f) } ?: "—")
        PairRow("Thermal status", listOf("Nominal", "Light", "Moderate", "Severe", "Critical", "Emergency", "Shutdown")
            .getOrNull(thermal ?: -1) ?: "—")
    }
}

@Composable
private fun RefreshPanel(app: Zentop, interval: Int) {
    Island {
        Section("REFRESH")
        TabStrip(listOf("1 s", "2 s", "5 s"), "$interval s", true) { label ->
            val s = label.substringBefore(' ').toInt()
            app.seconds.value = s
            app.prefs.edit { putInt("seconds", s) }
        }
        Hint("Memory is sampled at most every 5 s. Enable Shizuku in Processes for supported CPU and temperature readings.")
    }
}
