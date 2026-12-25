package io.github.t0or1.zentop

import java.io.File
import org.junit.Assert.*
import org.junit.Test

class SamplesTest {
    private val task = Task(11, 52, "com.example)", "R", 32768, 16)
    @Test fun parsesNamesAndUsesDevicePageSize() {
        val line = "11 (com.example)) R 1 2 3 4 5 6 7 8 9 10 7 9 13 14 15 16 17 18 52 20 2 22 23"
        assertEquals(task, parseTask(line, 16384))
        assertEquals(8192L, parseTask(line, 4096)?.rss)
    }
    @Test fun toleratesIncompleteProcessReads() {
        listOf("", "1 (bad", "1 (a b) Z 1", "1 ()").forEach { assertNull(parseTask(it, 4096)) }
    }
    @Test fun pidReuseResetsTheBaseline() {
        assertNull(withCpu(task, task.copy(start = 0), 1000, 100).cpu)
        assertNull(withCpu(task, null, 1000, 100).cpu)
        assertNull(withCpu(task, task, 0, 100).cpu)
        assertNull(withCpu(task, task.copy(ticks = 50), 1000, 100).cpu)
    }
    @Test fun multiCoreLoadCanExceedOneCore() {
        assertEquals(150f, withCpu(task.copy(ticks = 316), task, 2000, 100).cpu)
    }
    @Test fun aggregateExcludesGuestAndWait() {
        val old = cpuTicks("cpu  20 0 10 80 10 0 0 0 10 0")
        val new = cpuTicks("cpu  40 0 20 140 20 0 0 0 12 0")
        assertEquals(30f, share(new, old))
        assertNull(share(old, new))
        assertNull(share(new, new))
        assertNull(cpuTicks("cpu 1"))
    }
    @Test fun handlesNetworkResets() {
        assertEquals(500L, rate(1200, 200, 2000))
        assertNull(rate(200, 500, 2000))
        assertNull(rate(1, -1, 2000))
        assertNull(rate(200, 100, 0))
    }
    @Test fun historyUsesElapsedTime() {
        var rows = emptyList<Reading>()
        for (i in 0..100) rows = history(rows, Reading(i * 2000L))
        assertEquals(30, rows.size)
        assertEquals(1, history(rows, Reading(300000L)).size)
    }
    @Test fun chartPreservesTotals() {
        val top = slices((0L..10L).map { Tile("folder$it", it) })
        assertEquals(8, top.size)
        assertEquals(Tile("Others", 6), top.last())
        assertEquals(55, top.sumOf { it.size })
        assertTrue(slices(listOf(Tile("empty", 0))).isEmpty())
    }
    @Test fun storageSeparatesReservedFromUsed() {
        val disk = storage(1000, 600, 530)!!
        assertEquals(400L, disk.used)
        assertEquals(530L, disk.available)
        assertEquals(70L, disk.reserved)
        assertEquals(0L, storage(1000, 0, 0)!!.reserved)
        assertNull(storage(0, 0, 0))
        assertNull(storage(1000, 900, 950))
        assertNull(storage(1000, 1200, 800))
    }

    @Test fun unsupportedIsNotZero() {
        assertEquals("—", bytes(null))
        assertEquals("—", degrees(null))
    }

    @Test fun alreadyRankedFilesPreserveTiesAndTotals() {
        for (n in listOf(0, 1, 7, 8, 50000)) {
            val items = List(n) { Tile("same", (n - it).toLong() / 2) }
            val chart = rankedSlices(items)
            assertEquals(items.filter { it.size > 0 }.take(7), chart.take(7))
            assertEquals(items.sumOf { it.size }, chart.sumOf { it.size })
            assertTrue(chart.size <= 8)
        }
    }

    @Test fun filterAndSortLeaveTheSnapshotIntact() {
        val a = task.copy(pid = 7, name = "Browser", cpu = 2f)
        val b = a.copy(pid = 8, name = "Browser Helper", rss = 99999)
        val rows = listOf(task, a, b)
        assertEquals(listOf(a, b, task), processRows(rows, "", true))
        assertEquals(listOf(b, a), processRows(rows, "bRoW", false))
        assertEquals(listOf(a), processRows(rows, "7", false))
        assertTrue(processRows(rows, "007", true).isEmpty())
        assertEquals(listOf(task, a, b), rows)
    }

    @Test fun statFieldsHandleSignedAndTruncatedValues() {
        val line = "11 (name ) with spaces) R 1 2 3 4 5 6 7 8 9 10 7 9 13 14 15 16 17 18 52 20 -1"
        assertEquals(task.copy(name = "name ) with spaces", rss = 0), parseTask(line, 4096))
        assertNull(parseTask(line.substringBeforeLast(' '), 4096))
        assertNull(parseTask(line.replace(" 52 ", " 9223372036854775808 "), 4096))
        assertNull(parseTask(line, 0))
    }

    @Test fun statBufferHandlesShortReadsAndUtf8Boundaries() {
        val file = File.createTempFile("proc", ".stat")
        val buffer = ByteArray(1024)
        try {
            for (length in listOf(0, 1023, 1024, 1025, 8193, 2)) {
                val text = "a".repeat(length) + "β task) S 1 2 3\n"
                file.writeText(text)
                assertEquals(text.trim(), file.readStat(buffer))
            }
            file.writeBytes(byteArrayOf())
            assertEquals("", file.readStat(buffer))
        } finally {
            file.delete()
        }
    }

    @Test fun historyPreservesCutoffAndDoesNotMutatePreviousFrames() {
        for (size in listOf(0, 1, 59, 60, 80)) {
            val old = List(size) { Reading(it * 500L) }
            val snapshot = old.toList()
            for (at in listOf(59_999L, 60_000L, 60_001L, 130_000L)) {
                val next = Reading(at)
                val expected = old.dropWhile { at - it.at >= 60_000 }.takeLast(59) + next
                assertEquals(expected, history(old, next))
                assertEquals(snapshot, old)
            }
        }
    }
}
