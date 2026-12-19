package io.github.t0or1.zentop

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.ui.Modifier
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.*
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.compose.LifecycleStartEffect
import kotlinx.coroutines.*

private data class Scan(val items: List<Tile>, val partial: Boolean)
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
                if (visited.size >= 50000) return Scan(sizes.values.toList(), true)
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
    return Scan(sizes.values.toList(), partial)
}

@Composable
fun Files(app: Zentop) {
    val frame by app.frames.collectAsStateWithLifecycle()
    val row = frame.now
    val p = LocalColors.current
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
                        val scan = scan(app.contentResolver, uri)
                        scan.copy(items = scan.items.sortedByDescending { it.size })
                    }
                } catch (cancel: CancellationException) { throw cancel }
                catch (_: Exception) { error = true }
                finally { if (work == coroutineContext[Job]) work = null }
            }
        }
    }
    LazyColumn(Modifier.fillMaxSize()) {
        item {
            Section("INTERNAL STORAGE", bytes(row.disk.takeIf { it > 0 }))
            Meter("AVAILABLE TO APPS", bytes(row.free.takeIf { row.disk > 0 }), if (row.disk > 0) row.free.toFloat() / row.disk else null, p.hot)
            Section("FOLDER MAP")
            Hint("Select a folder to compare file sizes, grouped by top-level directory. Up to 50,000 entries per scan.")
            if (work == null) Choice("Choose folder", true) { picker.launch(null) }
            else Choice("Cancel scan") { work?.cancel() }
            if (error) Hint("Could not read this folder. Try another location.")
            result?.let {
                if (it.partial) Hint("Partial scan · entry limit or missing sizes")
                if (it.items.isEmpty()) Hint("No visible files.")
                Breakdown(it.items, ::bytes)
            }
        }
        items(result?.items.orEmpty()) { PairRow(it.label, bytes(it.size)) }
    }
}
