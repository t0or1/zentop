package io.github.t0or1.zentop

import kotlin.math.roundToLong

data class CpuTicks(val total: Long, val busy: Long)
data class Task(val pid: Int, val start: Long, val name: String, val state: String,
                val rss: Long, val ticks: Long, val cpu: Float? = null)
data class Storage(val total: Long, val used: Long, val available: Long) {
    val reserved get() = total - used - available
}

fun storage(total: Long, free: Long, available: Long): Storage? {
    if (total <= 0 || free !in 0..total || available !in 0..free) return null
    return Storage(total, total - free, available)
}

data class Reading(val at: Long = 0, val ram: Long = 0, val available: Long = 0,
    val storage: Storage? = null, val battery: Int? = null, val temp: Float? = null,
    val current: Int? = null, val thermal: Int? = null, val rx: Long? = null, val tx: Long? = null,
    val cpu: Float? = null, val sensors: Map<String, Float> = emptyMap())
data class Frame(val now: Reading = Reading(), val history: List<Reading> = emptyList(),
    val tasks: List<Task> = emptyList(), val partial: Boolean = false, val message: String? = null)

fun rate(bytes: Long, before: Long, ms: Long): Long? =
    if (before < 0 || bytes < before || ms <= 0) null else ((bytes - before) * 1000.0 / ms).roundToLong()

fun cpuTicks(line: String): CpuTicks? {
    val values = line.split(' ').filter { it.isNotBlank() }.drop(1).take(8).map { it.toLongOrNull() ?: return null }
    if (values.size < 4) return null
    val total = values.sum()
    return CpuTicks(total, total - values[3] - values.getOrElse(4) { 0 })
}

// comm may contain spaces and closing parentheses. The remaining fields start at state (#3).
fun parseTask(stat: String, pageSize: Long): Task? {
    val left = stat.indexOf('(')
    val right = stat.lastIndexOf(')')
    if (left < 1 || right <= left || pageSize <= 0) return null
    val f = stat.substring(right + 1).trim().split(' ', limit = 23)
    if (f.size < 22) return null
    return Task(stat.substring(0, left).trim().toIntOrNull() ?: return null,
        f[19].toLongOrNull() ?: return null, stat.substring(left + 1, right), f[0],
        (f[21].toLongOrNull() ?: return null).coerceAtLeast(0) * pageSize,
        (f[11].toLongOrNull() ?: return null) + (f[12].toLongOrNull() ?: return null))
}

fun withCpu(now: Task, old: Task?, elapsed: Long, hz: Long): Task {
    if (old == null || old.pid != now.pid || old.start != now.start ||
        now.ticks < old.ticks || elapsed <= 0 || hz <= 0) return now
    return now.copy(cpu = (now.ticks - old.ticks) * 100000f / hz / elapsed)
}

fun share(now: CpuTicks?, old: CpuTicks?): Float? {
    if (now == null || old == null || now.total <= old.total) return null
    val used = now.busy - old.busy
    return if (used in 0..(now.total - old.total)) used * 100f / (now.total - old.total) else null
}

fun history(old: List<Reading>, next: Reading) =
    old.dropWhile { next.at - it.at >= 60_000 }.takeLast(59) + next

data class Usage(val pkg: String, val label: String, val duration: Long, val last: Long)
data class Tile(val label: String, val size: Long)
fun slices(items: List<Tile>): List<Tile> {
    val ranked = items.filter { it.size > 0 }.sortedByDescending { it.size }
    if (ranked.size <= 7) return ranked
    return ranked.take(7) + Tile("Others", ranked.drop(7).sumOf { it.size })
}

fun bytes(n: Long?): String {
    if (n == null || n < 0) return "—"
    if (n < 1024) return "$n B"
    var v = n / 1024.0
    var i = 0
    while (v >= 1024 && i < 3) { v /= 1024; i++ }
    return "%.1f %s".format(v, listOf("KiB", "MiB", "GiB", "TiB")[i])
}
fun percent(n: Float?) = n?.let { "%.1f%%".format(it) } ?: "—"
fun degrees(n: Float?) = n?.let { "%.1f°C".format(it) } ?: "—"
fun duration(ms: Long) = if (ms < 60000) "%ds".format(ms / 1000) else "%dh %02dm".format(ms / 3600000, ms / 60000 % 60)
