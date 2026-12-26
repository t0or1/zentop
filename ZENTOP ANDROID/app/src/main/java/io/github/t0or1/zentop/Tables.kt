package io.github.t0or1.zentop

import android.app.AppOpsManager
import android.app.usage.UsageStatsManager
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Process
import android.provider.Settings
import androidx.core.content.edit
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.text.DateFormat
import java.util.Calendar
import java.util.Date

@Composable
private fun Search(query: String, update: (String) -> Unit) {
    val p = LocalColors.current
    BasicTextField(value = query, onValueChange = update, singleLine = true,
        cursorBrush = SolidColor(p.accent), textStyle = TextStyle(color = p.ink, fontSize = 15.sp),
        modifier = Modifier.fillMaxWidth().padding(vertical = 6.dp).background(p.panel).padding(13.dp),
        decorationBox = { field ->
            if (query.isEmpty()) Label("Search…", color = p.muted)
            field()
        })
}

private fun Zentop.allowed() = getSystemService(AppOpsManager::class.java)
    .checkOpNoThrow(AppOpsManager.OPSTR_GET_USAGE_STATS, Process.myUid(), packageName) == AppOpsManager.MODE_ALLOWED

internal fun PackageManager.usageLabel(pkg: String): String = try {
    getApplicationLabel(getApplicationInfo(pkg, 0)).toString().lineSequence()
        .first().trim().takeIf { it.isNotEmpty() } ?: pkg
} catch (_: PackageManager.NameNotFoundException) {
    pkg
} catch (_: SecurityException) {
    pkg
}

private fun Zentop.usage(): List<Usage> {
    val end = System.currentTimeMillis()
    val start = Calendar.getInstance().apply {
        set(Calendar.HOUR_OF_DAY, 0)
        set(Calendar.MINUTE, 0)
        set(Calendar.SECOND, 0)
        set(Calendar.MILLISECOND, 0)
    }.timeInMillis
    return getSystemService(UsageStatsManager::class.java).queryAndAggregateUsageStats(start, end)
        .values.filter { it.totalTimeInForeground > 0 && it.lastTimeUsed >= start }.map { row ->
            val pkg = row.packageName
            Usage(pkg, packageManager.usageLabel(pkg), row.totalTimeInForeground, row.lastTimeUsed)
        }
}

@Composable
fun Apps(app: Zentop) {
    var query by rememberSaveable { mutableStateOf("") }
    var recent by rememberSaveable { mutableStateOf(false) }
    var allowed by remember { mutableStateOf(false) }
    var data by remember { mutableStateOf<List<Usage>?>(null) }
    var inspect by remember { mutableStateOf<Usage?>(null) }
    var refresh by remember { mutableIntStateOf(0) }
    val scope = rememberCoroutineScope()
    val p = LocalColors.current
    LifecycleResumeEffect(refresh) {
        allowed = app.allowed()
        data = null
        val job = scope.launch {
            if (allowed) data = withContext(Dispatchers.IO) { runCatching { app.usage() }.getOrDefault(emptyList()) }
        }
        onPauseOrDispose { job.cancel() }
    }
    if (!allowed) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            Section("APP USAGE")
            Hint("Grant usage access to see foreground time and recently used apps. Your data stays on this device.")
            Choice("Open usage access", true) { app.open(Intent(Settings.ACTION_USAGE_ACCESS_SETTINGS)) }
        }
        return
    }
    val rows = remember(query, recent, data) {
        data.orEmpty().filter { it.label.contains(query, true) || it.pkg.contains(query, true) }
            .sortedByDescending { if (recent) it.last else it.duration }
    }
    Column {
        Section("FOREGROUND TIME", "DAILY ESTIMATE")
        Search(query) { query = it }
        Controls {
            Choice("Usage", !recent) { recent = false }
            Choice("Recent", recent) { recent = true }
            Choice("Refresh") { refresh++ }
        }
        LazyColumn(Modifier.weight(1f)) {
            item {
                val chart = remember(rows, recent) {
                    val tiles = rows.map { Tile(it.label, it.duration) }
                    if (recent) slices(tiles) else rankedSlices(tiles)
                }
                Breakdown(chart, ::duration)
            }
            if (rows.isEmpty()) item { Hint(if (data == null) "Loading…" else "No usage data for this selection.") }
            items(rows, key = { it.pkg }) { row ->
                Row(Modifier.clickable { inspect = row }.fillMaxWidth().padding(vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Label(row.label, bold = true)
                        Label(DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(row.last)), color = p.muted, size = 12)
                    }
                    Label(duration(row.duration), color = p.hot, bold = true)
                }
                Rule()
            }
        }
    }
    inspect?.let { row ->
        Panel(row.label, { inspect = null }) {
            Hint(row.pkg)
            PairRow("Foreground", duration(row.duration))
            PairRow("Last used", DateFormat.getTimeInstance().format(Date(row.last)))
            Hint("Manage this app in Android settings. Android will ask for confirmation before stopping it.")
            Choice("Open app settings", true) {
                app.open(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", row.pkg, null)))
            }
        }
    }
}

@Composable
private fun Panel(title: String, dismiss: () -> Unit, body: @Composable ColumnScope.() -> Unit) {
    Dialog(onDismissRequest = dismiss) {
        Column(Modifier.fillMaxWidth().background(LocalColors.current.bg)
            .verticalScroll(rememberScrollState()).padding(18.dp)) {
            Label(title, bold = true, size = 18, lines = 3)
            body()
            Choice("Close", action = dismiss)
        }
    }
}

@Composable
fun Processes(app: Zentop) {
    val p = LocalColors.current
    val bridge = app.advanced
    val state by bridge.state.collectAsStateWithLifecycle()
    val frame by app.frames.collectAsStateWithLifecycle()
    var query by rememberSaveable { mutableStateOf("") }
    var cpu by rememberSaveable { mutableStateOf(true) }
    var paused by remember { mutableStateOf<Frame?>(null) }
    var selected by remember { mutableStateOf<Task?>(null) }
    androidx.lifecycle.compose.LifecycleStartEffect(paused == null, state) {
        app.processes.value = paused == null && state == "ON"
        onStopOrDispose { app.processes.value = false }
    }
    val current = paused ?: frame
    val rows = remember(current.tasks, query, cpu) {
        processRows(current.tasks, query, cpu)
    }
    LaunchedEffect(state) {
        if (state != "ON") { paused = null; selected = null }
        else app.prefs.edit { putBoolean("advanced", true) }
    }
    Column {
        Section("SHIZUKU", if (state == "ON") "ON" else "OFF")
        if (state != "ON") {
            Hint("Live processes require the optional Shizuku service. Access is read-only. Apps shows recent usage without Shizuku.")
            Choice("Connect Shizuku", true) { bridge.connect() }
            if (state != "OFF") {
                Label(state, Modifier.padding(top = 6.dp).semantics { liveRegion = LiveRegionMode.Polite },
                    LocalColors.current.accent, 13, bold = true, lines = 3)
            }
            return@Column
        }
        Controls {
            Choice("CPU", cpu) { cpu = true }
            Choice("RAM", !cpu) { cpu = false }
            Choice(if (paused == null) "Pause" else "Resume") { paused = if (paused == null) frame else null }
            Choice("Disconnect") {
                app.prefs.edit { putBoolean("advanced", false) }
                bridge.close()
            }
        }
        Search(query) { query = it }
        current.message?.let { Hint(it) }
        if (current.partial) Hint("Partial sample · list size limit reached")
        Row(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
            Label("PROCESS (" + rows.size + ")", Modifier.weight(1f), p.muted, 11, true)
            Label("CPU / CORE", Modifier.width(83.dp), p.muted, 11, true)
            Label("RSS", Modifier.width(86.dp), p.muted, 11, true)
        }
        LazyColumn(Modifier.weight(1f)) {
            items(rows, key = { it.pid }) { task ->
                Row(Modifier.fillMaxWidth().clickable { selected = task }.padding(vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f).padding(end = 5.dp)) {
                        Label(task.name, bold = (task.cpu ?: 0f) > 0f)
                        Label("PID " + task.pid, color = p.muted, size = 11)
                    }
                    Label(percent(task.cpu), Modifier.width(83.dp), if ((task.cpu ?: 0f) >= 5f) p.hot else p.ink, 13)
                    Label(bytes(task.rss), Modifier.width(86.dp), size = 13)
                }
                Rule()
            }
        }
    }
    selected?.let { chosen ->
        val live = current.tasks.find { it.pid == chosen.pid && it.start == chosen.start }
        Panel(chosen.name, { selected = null }) {
            PairRow("PID", chosen.pid.toString())
            if (live == null) Hint("Process ended or is no longer visible.")
            else {
                PairRow("State", live.state)
                PairRow("CPU per core", percent(live.cpu))
                PairRow("Resident memory", bytes(live.rss))
                PairRow("CPU ticks", live.ticks.toString())
            }
            Choice("Copy PID") {
                app.getSystemService(android.content.ClipboardManager::class.java)
                    .setPrimaryClip(android.content.ClipData.newPlainText("PID", chosen.pid.toString()))
            }
        }
    }
}
