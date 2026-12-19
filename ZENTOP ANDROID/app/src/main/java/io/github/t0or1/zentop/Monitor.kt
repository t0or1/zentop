package io.github.t0or1.zentop

import android.app.ActivityManager
import android.app.Application
import android.content.Intent
import android.content.IntentFilter
import android.net.TrafficStats
import android.os.*
import android.system.Os
import android.system.OsConstants
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*

class Zentop : Application() {
    var visible = false
    val prefs by lazy { getSharedPreferences("display", MODE_PRIVATE) }
    val advanced by lazy { Advanced(this) }
    val processes = MutableStateFlow(false)
    val seconds by lazy { MutableStateFlow(prefs.getInt("seconds", 2).coerceIn(1, 5)) }
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    @OptIn(ExperimentalCoroutinesApi::class)
    val frames by lazy {
        combine(advanced.reader, processes, seconds) { reader, list, s -> Triple(reader, list, s) }
            .flatMapLatest { (reader, list, s) ->
                flow {
                    val sampler = Sampler(this@Zentop)
                    while (currentCoroutineContext().isActive) {
                        val raw = try { reader?.sample(list) } catch (_: Exception) {
                            withContext(Dispatchers.Main) {
                                if (advanced.reader.value === reader) advanced.close("Disconnected")
                            }
                            null
                        }
                        emit(sampler.collect(raw, list))
                        delay(s * 1000L)
                    }
                }.flowOn(Dispatchers.IO)
            }.stateIn(scope, SharingStarted.WhileSubscribed(0, 0), Frame())
    }
}

private class Sampler(private val app: Application) {
    private val memory = app.getSystemService(ActivityManager::class.java)
    private val power = app.getSystemService(PowerManager::class.java)
    private val battery = app.getSystemService(BatteryManager::class.java)
    private val hz = Os.sysconf(OsConstants._SC_CLK_TCK)
    private val info = ActivityManager.MemoryInfo()
    private var last = Frame()
    private var rx = -1L
    private var tx = -1L
    private var ticks: CpuTicks? = null
    private var diskAt = -60000L
    private var disk = 0L
    private var free = 0L
    private var memoryAt = -5000L

    fun collect(raw: String?, list: Boolean): Frame {
        val at = SystemClock.elapsedRealtime()
        val elapsed = at - last.now.at
        if (at - memoryAt >= 5000) {
            memory.getMemoryInfo(info)
            memoryAt = at
        }
        if (at - diskAt >= 60000) {
            val stat = StatFs(app.filesDir.path)
            disk = stat.totalBytes
            free = stat.availableBytes
            diskAt = at
        }
        val bat = app.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        val level = bat?.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) ?: -1
        val scale = bat?.getIntExtra(BatteryManager.EXTRA_SCALE, 0) ?: 0
        val current = runCatching { battery.getIntProperty(BatteryManager.BATTERY_PROPERTY_CURRENT_NOW) }
            .getOrNull()?.takeUnless { it == Int.MIN_VALUE }
        val sensors = mutableMapOf<String, Float>()
        val tasks = mutableListOf<Task>()
        val old = last.tasks.associateBy { it.pid }
        var cpu: CpuTicks? = null
        var truncated = false
        raw?.lineSequence()?.forEach { line ->
            when {
                line.startsWith("cpu ") -> cpu = cpuTicks(line)
                line == "!" -> truncated = true
                line.startsWith("T\t") -> {
                    val f = line.split('\t')
                    f.getOrNull(2)?.toFloatOrNull()?.let { value ->
                        sensors[f[1]] = maxOf(sensors[f[1]] ?: 0f, value / 1000f)
                    }
                }
                line.startsWith("P\t") -> {
                    val f = line.split('\t')
                    if (f.size == 7) {
                        val p = Task(f[1].toInt(), f[2].toLong(), f[3], f[4], f[5].toLong(), f[6].toLong())
                        tasks += withCpu(p, old[p.pid], elapsed, hz)
                    }
                }
            }
        }
        val down = TrafficStats.getTotalRxBytes()
        val up = TrafficStats.getTotalTxBytes()
        val row = Reading(at, info.totalMem, info.availMem, disk, free,
            if (scale > 0 && level >= 0) 100 * level / scale else null,
            bat?.takeIf { it.hasExtra(BatteryManager.EXTRA_TEMPERATURE) }
                ?.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, 0)?.div(10f),
            current, runCatching { power.currentThermalStatus }.getOrNull(),
            rate(down, rx, elapsed), rate(up, tx, elapsed), share(cpu, ticks), sensors)
        ticks = cpu
        rx = down
        tx = up
        last = Frame(row, history(last.history, row), tasks, truncated,
            if (list && raw != null && tasks.isEmpty()) "Process data unavailable on this device" else null)
        return last
    }
}
