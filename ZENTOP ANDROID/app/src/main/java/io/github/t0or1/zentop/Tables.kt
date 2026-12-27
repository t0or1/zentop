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
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.contentDescription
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
private fun Search(query: String, hint: String, update: (String) -> Unit) {
    val p = LocalColors.current
    BasicTextField(value = query, onValueChange = update, singleLine = true,
        cursorBrush = SolidColor(p.accent), textStyle = TextStyle(fontFamily = inter, color = p.ink, fontSize = 15.sp),
        modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp).heightIn(min = 48.dp)
            .background(p.surface, CircleShape).focusRing(CircleShape).semantics { contentDescription = hint }
            .padding(horizontal = 16.dp, vertical = 12.dp),
        decorationBox = { field ->
            Box(contentAlignment = Alignment.CenterStart) {
                if (query.isEmpty()) Label(hint, color = p.muted)
                field()
            }
        })
}

@Composable
internal fun Modifier.tableRow(index: Int, count: Int): Modifier {
    val shape = when {
        count == 1 -> island
        index == 0 -> RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp)
        index == count - 1 -> RoundedCornerShape(bottomStart = 16.dp, bottomEnd = 16.dp)
        else -> androidx.compose.ui.graphics.RectangleShape
    }
    return fillMaxWidth().background(LocalColors.current.panel, shape).padding(horizontal = 12.dp)
}

@Composable
private fun SortPills(first: String, second: String, firstSelected: Boolean, width: androidx.compose.ui.unit.Dp, select: (Boolean) -> Unit) {
    // Controls scroll as one group. Bound the inner strip even in a horizontally scrolling parent.
    val scale = androidx.compose.ui.platform.LocalDensity.current.fontScale.coerceAtLeast(1f)
    Box(Modifier.width(width * scale).background(LocalColors.current.surface, CircleShape)) {
        TabStrip(listOf(first, second), if (firstSelected) first else second, true) { select(it == first) }
    }
}

@Composable
private fun EmptySearch(clear: () -> Unit) {
    Island {
        Hint("No matches for this search.")
        Choice("Clear search", true, clear)
    }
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
    var data by remember { mutableStateOf<UsageSnapshot?>(null) }
    var inspect by remember { mutableStateOf<Usage?>(null) }
    var refresh by remember { mutableIntStateOf(0) }
    val scope = rememberCoroutineScope()
    val p = LocalColors.current
    LifecycleResumeEffect(refresh) {
        allowed = app.allowed()
        data = null
        val job = scope.launch {
            if (allowed) data = withContext(Dispatchers.IO) { UsageSnapshot(runCatching { app.usage() }.getOrDefault(emptyList())) }
        }
        onPauseOrDispose { job.cancel() }
    }
    if (!allowed) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            Island {
                Section("APP USAGE")
                Hint("Grant usage access to see foreground time and recently used apps. Your data stays on this device.")
                Choice("Open usage access", true) { app.open(Intent(Settings.ACTION_USAGE_ACCESS_SETTINGS)) }
            }
        }
        return
    }
    val rows = remember(query, data, recent) { data?.rows(query, recent).orEmpty() }
    val time = remember(androidx.compose.ui.platform.LocalConfiguration.current) {
        DateFormat.getTimeInstance(DateFormat.SHORT)
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp)) {
        item("toolbar") {
            Island {
                Section("FOREGROUND TIME", "DAILY ESTIMATE")
                Search(query, "Search apps or packages") { query = it }
                Controls {
                    SortPills("Usage", "Recent", !recent, 158.dp) { recent = !it }
                    Choice("Refresh") { refresh++ }
                }
            }
            Spacer(Modifier.height(10.dp))
        }
        if (rows.isEmpty()) item("empty") {
            if (query.isNotEmpty() && data != null) EmptySearch { query = "" }
            else Hint(if (data == null) "Loading…" else "No usage data for this selection.")
        } else item("chart") {
            Island { Breakdown(remember(rows, recent) { usageChart(rows, recent) }, ::duration) }
            Spacer(Modifier.height(10.dp))
        }
        itemsIndexed(rows, key = { _, row -> row.pkg }) { i, row ->
            Column(Modifier.tableRow(i, rows.size)) {
                Row(Modifier.clickable { inspect = row }.fillMaxWidth().padding(vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Label(row.label, bold = true)
                        Label(remember(row.last, time) { time.format(Date(row.last)) }, color = p.muted, size = 12)
                    }
                    Label(duration(row.duration), color = p.hot, bold = true)
                }
                if (i < rows.lastIndex) Rule()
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
        Column(Modifier.fillMaxWidth().clip(island).panelSurface()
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
    val frame = app.frames.collectAsStateWithLifecycle()
    var query by rememberSaveable { mutableStateOf("") }
    var cpu by rememberSaveable { mutableStateOf(true) }
    var paused by remember { mutableStateOf<Frame?>(null) }
    var selected by remember { mutableStateOf<Task?>(null) }
    androidx.lifecycle.compose.LifecycleStartEffect(paused == null, state) {
        app.processes.value = paused == null && state == "ON"
        onStopOrDispose { app.processes.value = false }
    }
    val current = if (state == "ON") paused ?: frame.value else null
    LaunchedEffect(state) {
        if (state != "ON") { paused = null; selected = null }
        else app.prefs.edit { putBoolean("advanced", true) }
    }
    if (current == null) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            Island {
                Section("SHIZUKU", "OFF")
                Hint("Live processes require the optional Shizuku service. Access is read-only. Apps shows recent usage without Shizuku.")
                Choice("Connect Shizuku", true) { bridge.connect() }
                if (state != "OFF") {
                    Label(state, Modifier.padding(top = 6.dp).semantics { liveRegion = LiveRegionMode.Polite },
                        p.accent, 13, bold = true, lines = 3)
                }
            }
        }
        return
    }
    val stacked = androidx.compose.ui.platform.LocalDensity.current.fontScale > 1.2f
    val rows = remember(current.tasks, query, cpu) { processRows(current.tasks, query, cpu) }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp)) {
        item("toolbar") {
            Island {
                Section("SHIZUKU", "ON")
                Controls {
                    SortPills("CPU", "RAM", cpu, 112.dp) { cpu = it }
                    Choice(if (paused == null) "Pause" else "Resume") { paused = if (paused == null) current else null }
                    Choice("Disconnect") {
                        app.prefs.edit { putBoolean("advanced", false) }
                        bridge.close()
                    }
                }
                Search(query, "Search by name or PID") { query = it }
                current.message?.let { Hint(it) }
                if (current.partial) Hint("Partial sample · list size limit reached")
            }
            Spacer(Modifier.height(10.dp))
        }
        if (rows.isEmpty() && query.isNotEmpty()) item("empty") { EmptySearch { query = "" } }
        else item("columns") {
            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp)) {
                Label("PROCESS (" + rows.size + ")", Modifier.weight(1f), p.muted, 11, true)
                if (!stacked) {
                    Label("CPU / CORE", Modifier.width(83.dp), p.muted, 11, true)
                    Label("RSS", Modifier.width(80.dp), p.muted, 11, true)
                }
            }
        }
        itemsIndexed(rows, key = { _, task -> task.pid }) { i, task ->
            Column(Modifier.tableRow(i, rows.size)) {
                TaskRow(task, current.now.ram, stacked) { selected = task }
                if (i < rows.lastIndex) Rule()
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

@Composable
private fun TaskRow(task: Task, ram: Long, stacked: Boolean, inspect: () -> Unit) {
    val p = LocalColors.current
    val cpu = remember(task.cpu) { percent(task.cpu) }
    val rss = remember(task.rss) { bytes(task.rss) }
    val share = if (ram > 0) task.rss.toDouble() / ram else null
    val busy = (task.cpu ?: 0f) >= 20
    val heavy = share != null && share >= .05
    val processor = if (busy) p.hot else if ((task.cpu ?: 0f) < .5f) p.muted else p.ink
    val memory = if (heavy) p.hot else if (share != null && share < .005) p.muted else p.ink
    Row(Modifier.fillMaxWidth().clickable(onClick = inspect).heightIn(min = 48.dp).padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f).padding(end = 5.dp)) {
            Label(task.name, bold = busy, lines = if (stacked) 2 else 1)
            Label("PID " + task.pid, color = p.muted, size = 11)
            if (stacked) {
                Label("CPU / CORE   $cpu", color = processor, size = 13, bold = busy)
                Label("RSS   $rss", color = memory, size = 13, bold = heavy)
            }
        }
        if (!stacked) {
            Label(cpu, Modifier.width(83.dp), processor, 13, busy)
            Label(rss, Modifier.width(80.dp), memory, 13, heavy)
        }
    }
}
