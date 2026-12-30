package dev.skymitt.agent.service

import android.accessibilityservice.AccessibilityService
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioManager
import android.os.SystemClock
import android.view.KeyEvent
import android.view.accessibility.AccessibilityEvent
import dev.skymitt.agent.R
import dev.skymitt.agent.loop.Conductor
import dev.skymitt.agent.loop.Hub
import dev.skymitt.agent.loop.Phase
import kotlinx.coroutines.delay

/**
 * Lives as long as the user allows the accessibility access. It does nothing
 * until the user starts a session in the app.
 */
internal class AgentService : AccessibilityService() {
  private var conductor: Conductor? = null
  @Volatile private var lastChange = 0L
  private var lastVolumePress = 0L

  override fun onServiceConnected() {
    conductor = Conductor(this)
    current = this
    registerReceiver(screenOff, IntentFilter(Intent.ACTION_SCREEN_OFF))
    getSystemService(AudioManager::class.java).addOnModeChangedListener(mainExecutor, phoneCall)
  }

  override fun onAccessibilityEvent(event: AccessibilityEvent) {
    // Our own cloud moves too.
    if (event.packageName != packageName) lastChange = SystemClock.uptimeMillis()
  }

  override fun onInterrupt() = Unit

  /** Volume down twice stops everything, also the conversation. The first press still changes the volume. */
  override fun onKeyEvent(event: KeyEvent): Boolean {
    if (event.keyCode != KeyEvent.KEYCODE_VOLUME_DOWN || Hub.state.phase == Phase.OFF) return false
    if (event.action != KeyEvent.ACTION_DOWN || event.repeatCount > 0) return false
    val isSecond = event.eventTime - lastVolumePress < TWICE
    lastVolumePress = event.eventTime
    if (isSecond) conductor?.endTalk()
    return isSecond
  }

  override fun onUnbind(intent: Intent?): Boolean {
    if (current === this) current = null
    MicrophoneService.end(this)
    conductor?.close()
    conductor = null
    runCatching { unregisterReceiver(screenOff) }
    getSystemService(AudioManager::class.java).removeOnModeChangedListener(phoneCall)
    return super.onUnbind(intent)
  }

  /** The user locked the phone, so nobody watches. */
  private val screenOff = object : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = endSession()
  }

  /** During a call, Android would still let us listen. So we stop ourselves. */
  private val phoneCall = AudioManager.OnModeChangedListener { mode ->
    if (mode in CALLS && Hub.state.phase.isBusy) conductor?.endTalk(R.string.agent_call)
  }

  fun beginSession() = conductor?.begin() ?: Unit

  fun endSession() {
    conductor?.end()
    MicrophoneService.end(this)
  }

  fun stopTask() = conductor?.stop() ?: Unit

  fun endTalk() = conductor?.endTalk() ?: Unit

  fun listen() = conductor?.listen() ?: Unit

  fun ask(wish: String) = conductor?.ask(wish) ?: Unit

  fun keep() = conductor?.keep() ?: Unit

  fun again(name: String) = conductor?.again(name) ?: Unit

  /** Until nothing has moved for a moment. Some screens never rest, so not for long. */
  suspend fun waitUntilQuiet() {
    val start = SystemClock.uptimeMillis()
    delay(LEAST_WAIT)
    while (true) {
      val now = SystemClock.uptimeMillis()
      if (now - maxOf(lastChange, start) >= QUIET || now - start >= MOST_WAIT) return
      delay(20)
    }
  }

  companion object {
    /** Null while the user does not allow the access. */
    @Volatile
    var current: AgentService? = null
      private set

    private val CALLS = setOf(AudioManager.MODE_RINGTONE, AudioManager.MODE_IN_CALL, AudioManager.MODE_IN_COMMUNICATION)
    private const val TWICE = 450L
    private const val LEAST_WAIT = 60L
    private const val QUIET = 180L
    private const val MOST_WAIT = 1_500L
  }
}
