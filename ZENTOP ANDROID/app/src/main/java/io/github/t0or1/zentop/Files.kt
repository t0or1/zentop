package io.github.t0or1.zentop

import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.dp
import androidx.compose.ui.Modifier
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.runtime.*
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.compose.LifecycleStartEffect
import kotlinx.coroutines.*

private class Scan(entries: Collection<Tile>, val partial: Boolean) {
    val items = entries.sortedByDescending { it.size }
    val total = items.sumOf { it.size }
    val chart = rankedSlices(items)
}
private data class Folder(val id: String, val group: String?)

// Only traverse the user's selected document tree. Never retain a URI permission.
private suspend fun scan(resolver: ContentResolver, root: Uri): Scan {
    val pending = ArrayDeque<Folder>()
    val visited = hashSetOf<String>()
    val sizes = mutableMapOf<String, Tile>()
    val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME,
        Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE)
    var partial = false
    pending.add(Folder(DocumentsContract.getTreeDocumentId(root), null))
    while (pending.isNotEmpty()) {
        currentCoroutineContext().ensureActive()
        val (id, group) = pending.removeFirst()
        val uri = DocumentsContract.buildChildDocumentsUriUsingTree(root, id)
        val cursor = resolver.query(uri, columns, null, null, null)
        if (cursor == null) { partial = true; continue }
        cursor.use {
            while (it.moveToNext()) {
                currentCoroutineContext().ensureActive()
                if (visited.size >= 50000) return Scan(sizes.values, true)
                val child = it.getString(0) ?: continue
                if (!visited.add(child)) continue
                val directory = it.getString(2) == Document.MIME_TYPE_DIR
                val key = group ?: child
                val tile = sizes.getOrPut(key) { Tile(it.getString(1) ?: "Unnamed", 0) }
                if (directory) pending.add(Folder(child, key)) else {
                    if (it.isNull(3)) partial = true
                    sizes[key] = tile.copy(size = tile.size + it.getLong(3).coerceAtLeast(0))
                }
            }
        }
    }
    return Scan(sizes.values, partial)
}

@Composable
internal fun StorageSummary(disk: Storage?) {
    val p = LocalColors.current
    Island {
        Section("INTERNAL STORAGE", bytes(disk?.total))
        if (disk == null) {
            Hint("Storage data unavailable")
            return@Island
        }
        val used = disk.used.toFloat() / disk.total
        val available = disk.available.toFloat() / disk.total
        val sweep = revealProgress(Unit, 480)
        Box(Modifier.align(Alignment.CenterHorizontally).padding(vertical = 8.dp),
            contentAlignment = Alignment.Center) {
            Canvas(Modifier.size(156.dp).padding(9.dp)) {
                val stroke = Stroke(14.dp.toPx())
                val angle = 360 * (sweep?.value ?: 1f)
                drawCircle(p.rule, style = stroke)
                drawArc(p.accent, -90f, angle * used, false, style = stroke)
                drawArc(p.hot, -90f + angle * used, angle * available, false, style = stroke)
            }
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Label("%.0f%%".format(100 * used), size = 28, bold = true)
                Label("USED", color = p.muted, size = 11, bold = true, spacing = 1f)
            }
        }
        PairRow("Used", bytes(disk.used), p.accent)
        PairRow("Available to apps", bytes(disk.available), p.hot)
        if (disk.reserved > 0) PairRow("Reserved", bytes(disk.reserved), p.muted)
    }
}

@Composable
fun Files(app: Zentop) {
    val frame = app.frames.collectAsStateWithLifecycle()
    val disk by remember { derivedStateOf { frame.value.now.storage } }
    var result by remember { mutableStateOf<Scan?>(null) }
    var error by remember { mutableStateOf(false) }
    var work by remember { mutableStateOf<Job?>(null) }
    val scope = rememberCoroutineScope()
    LifecycleStartEffect(Unit) {
        onStopOrDispose { work?.cancel(); work = null }
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) {
            error = false
            result = null
            work = scope.launch {
                try {
                    result = withContext(Dispatchers.IO) {
                        scan(app.contentResolver, uri)
                    }
                } catch (cancel: CancellationException) { throw cancel }
                catch (_: Exception) { error = true }
                finally { if (work == coroutineContext[Job]) work = null }
            }
        }
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 20.dp)) {
        item {
            StorageSummary(disk)
            Choice("Manage storage") { app.open(Intent(Settings.ACTION_INTERNAL_STORAGE_SETTINGS)) }
            Spacer(Modifier.height(6.dp))
            Island {
                Section("FOLDER MAP", result?.let { bytes(it.total) }.orEmpty())
                Hint("Select a folder to compare file sizes, grouped by top-level directory. Up to 50,000 entries per scan.")
                if (work == null) Choice("Choose folder", true) { picker.launch(null) }
                else Choice("Cancel scan") { work?.cancel() }
                if (error) Hint("Could not read this folder. Try another location.")
                result?.let {
                    if (it.partial) Hint("Partial scan · entry limit or missing sizes")
                    if (it.items.isEmpty()) Hint("No visible files.")
                    Breakdown(it.chart, ::bytes)
                }
            }
            Spacer(Modifier.height(8.dp))
        }
        val entries = result?.items.orEmpty()
        items(entries.size) { i ->
            val entry = entries[i]
            Column(Modifier.tableRow(i, entries.size)) { PairRow(entry.label, bytes(entry.size)) }
        }
    }
}
