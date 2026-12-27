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
    var start = right + 1
    while (start < stat.length && stat[start].isWhitespace()) start++
    var state = ""
    var user = 0L
    var system = 0L
    var born = 0L
    // Walk fields 3..24 without allocating the unused columns or the tail.
    for (field in 3..24) {
        val end = stat.indexOf(' ', start).let { if (it < 0) stat.length else it }
        when (field) {
            3 -> state = stat.substring(start, end)
            14 -> user = stat.substring(start, end).toLongOrNull() ?: return null
            15 -> system = stat.substring(start, end).toLongOrNull() ?: return null
            22 -> born = stat.substring(start, end).toLongOrNull() ?: return null
            24 -> {
                val pages = stat.substring(start, end).trimEnd().toLongOrNull() ?: return null
                val pid = stat.substring(0, left).trim().toIntOrNull() ?: return null
                return Task(pid, born, stat.substring(left + 1, right), state,
                    pages.coerceAtLeast(0) * pageSize, user + system)
            }
        }
        if (end == stat.length) return null
        start = end + 1
    }
    return null
}

internal fun processRows(tasks: List<Task>, query: String, cpu: Boolean): List<Task> {
    if (tasks.isEmpty()) return emptyList()
    val rows = if (query.isEmpty()) ArrayList(tasks) else {
        // Preserve exact PID matching. For example, "007" must not match PID 7.
        val pid = query.toIntOrNull()?.takeIf { it.toString() == query }
        tasks.filterTo(ArrayList()) { it.name.contains(query, true) || it.pid == pid }
    }
    if (cpu) rows.sortWith { a, b -> (b.cpu ?: -1f).compareTo(a.cpu ?: -1f) }
    else rows.sortWith { a, b -> b.rss.compareTo(a.rss) }
    return rows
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

fun history(old: List<Reading>, next: Reading): List<Reading> {
    var first = 0
    while (first < old.size && next.at - old[first].at >= 60_000) first++
    first = maxOf(first, old.size - 59)
    val rows = ArrayList<Reading>(old.size - first + 1)
    while (first < old.size) rows.add(old[first++])
    rows.add(next)
    return rows
}

data class Usage(val pkg: String, val label: String, val duration: Long, val last: Long)
data class Tile(val label: String, val size: Long)
// Apps may be ordered by last use. Files are already ranked by size.
fun slices(items: List<Tile>) = rankedSlices(items.sortedByDescending { it.size })

internal fun rankedSlices(ranked: List<Tile>) = rankedSlices(ranked, Tile::size) { it }

private inline fun <T> rankedSlices(ranked: List<T>, sizeOf: (T) -> Long, tile: (T) -> Tile): List<Tile> {
    val top = ArrayList<Tile>(8)
    var rest = 0L
    for (item in ranked) {
        val size = sizeOf(item)
        if (size <= 0) break
        if (top.size < 7) top.add(tile(item)) else rest += size
    }
    if (rest > 0) top.add(Tile("Others", rest))
    return top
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

// Sort once per snapshot and mode. Filtering a stable ordering preserves ties.
internal class UsageSnapshot(records: List<Usage>) {
    private val usage = records.sortedWith { a, b -> b.duration.compareTo(a.duration) }
    private val latest by lazy(LazyThreadSafetyMode.NONE) {
        records.sortedWith { a, b -> b.last.compareTo(a.last) }
    }

    fun rows(query: String, recent: Boolean): List<Usage> {
        val ordered = if (recent) latest else usage
        return if (query.isEmpty()) ordered else ordered.filter {
            it.label.contains(query, true) || it.pkg.contains(query, true)
        }
    }
}

internal fun usageChart(rows: List<Usage>, recent: Boolean): List<Tile> {
    if (!recent) return rankedSlices(rows, Usage::duration) { Tile(it.label, it.duration) }
    // In Recent mode equal durations keep recency order. Retain only the top seven.
    val top = ArrayList<Usage>(8)
    var total = 0L
    for (row in rows) {
        if (row.duration <= 0) continue
        total += row.duration
        if (top.size == 7 && row.duration <= top.last().duration) continue
        var i = top.size
        while (i > 0 && top[i - 1].duration < row.duration) i--
        top.add(i, row)
        if (top.size > 7) top.removeAt(7)
    }
    val chart = top.mapTo(ArrayList(8)) { Tile(it.label, it.duration) }
    val rest = total - top.sumOf { it.duration }
    if (rest > 0) chart.add(Tile("Others", rest))
    return chart
}
