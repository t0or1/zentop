package io.github.t0or1.zentop

import android.content.ComponentName
import android.content.Context
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.os.IBinder
import android.system.Os
import android.system.OsConstants
import kotlinx.coroutines.flow.MutableStateFlow
import rikka.shizuku.Shizuku
import java.io.File
import kotlin.system.exitProcess

// Fixed read-only interface. No paths, PIDs or commands supplied by clients.
class ReaderService : IReader.Stub() {
    private val page = Os.sysconf(OsConstants._SC_PAGESIZE)
    private fun File.value() = runCatching { readText().trim() }.getOrNull()
    private fun String.clean() = replace('\t', ' ').replace('\n', ' ').replace('\r', ' ').take(100)

    override fun sample(listProcesses: Boolean, readSensors: Boolean) = buildString {
        runCatching { File("/proc/stat").bufferedReader().use { it.readLine() } }
            .getOrNull()?.takeIf { it.startsWith("cpu ") }?.let { appendLine(it) }
        if (readSensors) File("/sys/class/thermal").listFiles()?.filter { it.name.startsWith("thermal_zone") }
            ?.take(64)?.forEach { dir ->
                val type = File(dir, "type").value()?.clean() ?: return@forEach
                val temp = File(dir, "temp").value()?.toIntOrNull() ?: return@forEach
                if (temp in 1000..150000) appendLine("T\t$type\t$temp")
            }
        if (!listProcesses) return@buildString
        val buffer = ByteArray(1024)
        for (dir in File("/proc").listFiles().orEmpty()) {
            if (dir.name.toIntOrNull() == null) continue
            if (length > 160000) { appendLine("!"); break }
            val stat = runCatching { File(dir, "stat").readStat(buffer) }.getOrNull() ?: continue
            val p = parseTask(stat, page) ?: continue
            appendLine("P\t"+p.pid+"\t"+p.start+"\t"+p.name.clean()+"\t"+p.state+"\t"+p.rss+"\t"+p.ticks)
        }
    }

    override fun destroy(): Unit = exitProcess(0)
}

class Advanced(context: Context) : ServiceConnection {
    private val args = Shizuku.UserServiceArgs(ComponentName(context, ReaderService::class.java))
        .daemon(false).processNameSuffix("monitor").version(2)
    val state = MutableStateFlow("OFF")
    val reader = MutableStateFlow<IReader?>(null)
    private var bound = false
    private var wanted = false
    private val result = Shizuku.OnRequestPermissionResultListener { code, grant ->
        if (code == 71 && wanted) {
            if (grant == PackageManager.PERMISSION_GRANTED) connect() else close("Access denied")
        }
    }
    private val death = Shizuku.OnBinderDeadListener { close("Disconnected") }

    fun connect() {
        if (bound) return
        if (!Shizuku.pingBinder()) { close("Start Shizuku first"); return }
        runCatching {
            if (!wanted) {
                wanted = true
                Shizuku.addRequestPermissionResultListener(result)
                Shizuku.addBinderDeadListener(death)
            }
            if (Shizuku.checkSelfPermission() != PackageManager.PERMISSION_GRANTED) {
                state.value = "Awaiting permission"
                Shizuku.requestPermission(71)
            } else {
                state.value = "Connecting"
                bound = true
                Shizuku.bindUserService(args, this)
            }
        }.onFailure { close("Unavailable") }
    }

    override fun onServiceConnected(name: ComponentName, binder: IBinder) {
        if (!wanted || !bound) return
        reader.value = IReader.Stub.asInterface(binder)
        state.value = "ON"
    }

    override fun onServiceDisconnected(name: ComponentName) { close("Disconnected") }

    fun close(reason: String = "OFF") {
        val unbind = bound
        bound = false
        wanted = false
        reader.value = null
        state.value = reason
        Shizuku.removeRequestPermissionResultListener(result)
        Shizuku.removeBinderDeadListener(death)
        if (unbind) runCatching { Shizuku.unbindUserService(args, this, true) }
    }
}

// procfs reports zero file sizes and may return short reads. Reuse one buffer per sample.
internal fun File.readStat(buffer: ByteArray): String = inputStream().use { input ->
    var used = 0
    while (used < buffer.size) {
        val count = input.read(buffer, used, buffer.size - used)
        if (count < 0) return@use String(buffer, 0, used, Charsets.UTF_8).trim()
        if (count == 0) break
        used += count
    }
    // Keep the same handle and decode once, even if a UTF-8 character crosses the boundary.
    (buffer.copyOf(used) + input.readBytes()).toString(Charsets.UTF_8).trim()
}
