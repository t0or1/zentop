package io.github.t0or1.zentop

import android.Manifest
import android.app.*
import android.content.*
import android.content.pm.PackageManager
import android.graphics.PixelFormat
import androidx.core.net.toUri
import android.os.Build
import android.provider.Settings
import android.view.Gravity
import android.view.WindowManager
import android.widget.TextView
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.edit
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow

private val fields = listOf("RAM", "CPU", "Battery", "Temp", "Network")
private val corners = listOf("Top start", "Top end", "Bottom start", "Bottom end")
private val defaults = setOf("RAM", "Battery", "Temp")

fun hudText(r: Reading, selected: Set<String>) = buildList {
    if ("RAM" in selected) add("RAM  " + if (r.ram > 0) bytes(r.ram - r.available) else "—")
    if ("CPU" in selected) add("CPU  " + percent(r.cpu))
    if ("Battery" in selected) add("BAT  " + (r.battery?.let { "$it%" } ?: "—"))
    if ("Temp" in selected) add("BAT  " + degrees(r.temp))
    if ("Network" in selected) add("↓  " + bytes(r.rx) + "/s")
}.joinToString("\n")

@Composable
fun HudSettings(app: Zentop) {
    val prefs = app.prefs
    val running by HudService.running.collectAsStateWithLifecycle()
    val frame by app.frames.collectAsStateWithLifecycle()
    var enabled by remember { mutableStateOf(Settings.canDrawOverlays(app)) }
    var selected by remember { mutableStateOf(prefs.getStringSet("fields", defaults)!!.toSet()) }
    var corner by remember { mutableIntStateOf(prefs.getInt("corner", 0)) }
    var font by remember { mutableIntStateOf(prefs.getInt("font", 13)) }
    var alpha by remember { mutableIntStateOf(prefs.getInt("opacity", 80)) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { }
    LifecycleResumeEffect(Unit) {
        enabled = Settings.canDrawOverlays(app)
        onPauseOrDispose { }
    }
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 28.dp)) {
        Section("GAMING HUD", if (running) "LIVE" else "PREVIEW")
        Label(hudText(frame.now, selected), Modifier.background(LocalColors.current.panel).padding(12.dp),
            LocalColors.current.hot.copy(alpha = alpha / 100f), font, true, lines = 6)
        if (running) {
            val stopIntent = remember { Intent(app, HudService::class.java) }
            Choice("Stop HUD", true) { app.stopService(stopIntent) }
            Hint("Stop to edit. The HUD also stops when the screen turns off.")
            return@Column
        }
        Section("METRICS")
        Controls {
            fields.forEach { item ->
                Choice(item, item in selected) {
                    selected = (if (item in selected) selected - item else selected + item).ifEmpty { setOf(item) }
                    prefs.edit { putStringSet("fields", selected) }
                }
            }
        }
        Section("POSITION")
        Controls {
            corners.forEachIndexed { i, label ->
                Choice(label, corner == i) { corner = i; prefs.edit { putInt("corner", i) } }
            }
        }
        Section("TYPE SIZE")
        Controls {
            for (size in listOf(11, 13, 16, 20)) Choice("$size sp", font == size) {
                font = size
                prefs.edit { putInt("font", size) }
            }
        }
        Section("OPACITY")
        Controls {
            for (value in listOf(50, 65, 80)) Choice("$value%", alpha == value) {
                alpha = value
                prefs.edit { putInt("opacity", value) }
            }
        }
        Hint("Uses the active theme. Temperature refers to the battery. CPU requires Shizuku. Some games hide overlays.")
        if (!enabled) Choice("Allow display over apps", true) {
            app.open(Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, ("package:" + app.packageName).toUri()))
        } else if (Build.VERSION.SDK_INT >= 33 &&
            app.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            Hint("Enable notifications to keep a visible stop button while playing.")
            Choice("Enable notifications", true) { permission.launch(Manifest.permission.POST_NOTIFICATIONS) }
            Choice("Notification settings") { app.open(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, app.packageName)) }
        } else Choice("Start HUD", true) {
            runCatching { app.startForegroundService(Intent(app, HudService::class.java)) }
                .onFailure { Toast.makeText(app, "Cannot start HUD", Toast.LENGTH_SHORT).show() }
        }
    }
}

class HudService : Service() {
    companion object { val running = MutableStateFlow(false) }
    private val scope = CoroutineScope(Dispatchers.Main.immediate + SupervisorJob())
    private var label: TextView? = null
    private val screen = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) { stopSelf() }
    }
    override fun onBind(intent: Intent?) = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == "STOP" || !Settings.canDrawOverlays(this)) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (!running.value) runCatching { show() }.onFailure {
            Toast.makeText(this, "HUD unavailable on this device", Toast.LENGTH_SHORT).show()
            stopSelf()
        }
        return START_NOT_STICKY
    }

    private fun show() {
        val app = application as Zentop
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(NotificationChannel("hud", "Gaming HUD", NotificationManager.IMPORTANCE_LOW))
        val stop = PendingIntent.getService(this, 0, Intent(this, HudService::class.java).setAction("STOP"),
            PendingIntent.FLAG_IMMUTABLE)
        val open = PendingIntent.getActivity(this, 1, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE)
        val notification = Notification.Builder(this, "hud").setSmallIcon(R.drawable.logo)
            .setContentTitle("ZENTOP · Gaming HUD").setContentText("System monitor active")
            .setContentIntent(open).setOngoing(true)
            .addAction(Notification.Action.Builder(null, "Stop HUD", stop).build()).build()
        startForeground(7, notification)
        val prefs = app.prefs
        val palette = palettes[prefs.getInt("palette", 0)]
        val fields = prefs.getStringSet("fields", defaults)!!.toSet()
        val text = TextView(this).apply {
            setTextColor(palette.hot.toArgb())
            setBackgroundColor(palette.bg.toArgb())
            typeface = resources.getFont(R.font.inter_bold)
            textSize = prefs.getInt("font", 13).toFloat()
            val padding = (resources.displayMetrics.density * 8).toInt()
            setPadding(padding, padding, padding, padding)
        }
        val params = WindowManager.LayoutParams(-2, -2, WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE,
            PixelFormat.TRANSLUCENT).apply {
            val corner = prefs.getInt("corner", 0)
            gravity = (if (corner < 2) Gravity.TOP else Gravity.BOTTOM) or
                (if (corner % 2 == 0) Gravity.START else Gravity.END)
            alpha = prefs.getInt("opacity", 80) / 100f
        }
        getSystemService(WindowManager::class.java).addView(text, params)
        label = text
        registerReceiver(screen, IntentFilter(Intent.ACTION_SCREEN_OFF))
        running.value = true
        scope.launch {
            app.frames.collect {
                if (!Settings.canDrawOverlays(app)) stopSelf()
                else {
                    val next = hudText(it.now, fields)
                    if (text.text != next) text.text = next
                }
            }
        }
    }

    override fun onDestroy() {
        scope.cancel()
        running.value = false
        runCatching { unregisterReceiver(screen) }
        label?.let { runCatching { getSystemService(WindowManager::class.java).removeView(it) } }
        if (!(application as Zentop).visible) (application as Zentop).advanced.close()
        super.onDestroy()
    }
}
