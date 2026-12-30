package dev.skymitt.agent

import android.content.ComponentName
import android.content.Intent
import android.net.Uri
import android.provider.Settings.ACTION_ACCESSIBILITY_SETTINGS
import android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS
import android.provider.Settings.Secure
import dev.skymitt.agent.core.Check
import dev.skymitt.agent.eyes.Eyes
import dev.skymitt.agent.keys.KeyField
import dev.skymitt.agent.keys.Mode
import dev.skymitt.agent.keys.Settings
import dev.skymitt.agent.loop.Hub
import dev.skymitt.agent.loop.State
import dev.skymitt.agent.over.BigCloud
import dev.skymitt.agent.service.AgentService
import dev.skymitt.agent.service.MicrophoneService
import expo.modules.kotlin.exception.Exceptions
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition

/**
 * The only door between the screens in React Native and the part that works.
 * Settings and short messages go through it: never sound, pictures, the list of
 * the screen or the key.
 */
class AgentModule : Module() {
  private val context get() = appContext.reactContext ?: throw Exceptions.ReactContextLost()
  private val settings by lazy { Settings(context) }
  private val onState: (State) -> Unit = { sendEvent(CHANGE, it.forScreens()) }

  override fun definition() = ModuleDefinition {
    Name("SkymittAgent")
    Events(CHANGE)

    OnStartObserving { Hub.listen(onState) }
    OnStopObserving { Hub.forget(onState) }

    AsyncFunction("state") { Hub.state.forScreens() }
    Function("setup") {
      mapOf("isAllowed" to isAllowed(), "hasKey" to settings.hasKey, "mode" to settings.mode.word, "talks" to settings.talks)
    }
    Function("setMode") { word: String -> settings.mode = Mode.of(word) }
    Function("setTalks") { talks: Boolean -> settings.talks = talks }
    Function("deleteKey") { settings.deleteKey() }

    Function("openAccess") { open(Intent(ACTION_ACCESSIBILITY_SETTINGS)) }
    Function("openAppInfo") { open(Intent(ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${context.packageName}"))) }

    /** Call it only while the app is open. Android does not allow it later. */
    AsyncFunction("begin") {
      val service = AgentService.current ?: return@AsyncFunction false
      MicrophoneService.begin(context)
      service.beginSession()
      true
    }
    AsyncFunction("end") { AgentService.current?.endSession() }
    /** Ends only the task. An open conversation goes on. */
    AsyncFunction("stop") { AgentService.current?.stopTask() }
    AsyncFunction("endTalk") { AgentService.current?.endTalk() }
    AsyncFunction("listen") { AgentService.current?.listen() }
    AsyncFunction("ask") { wish: String -> AgentService.current?.ask(wish) }

    /** Tasks that work again without the AI. Only their names go to the screens. */
    Function("kept") { settings.kept.map { it.name } }
    AsyncFunction("keep") { AgentService.current?.keep() }
    AsyncFunction("again") { name: String -> AgentService.current?.again(name) }
    Function("forget") { name: String -> settings.forget(name) }

    /** What it can see right now, for the first test without AI. */
    AsyncFunction("look") {
      val service = AgentService.current ?: return@AsyncFunction null
      val eyes = Eyes(service)
      try {
        eyes.look().let { "${it.appName}\n${Check.list(it)}" }
      } finally {
        eyes.close()
      }
    }

    View(KeyField::class) {
      Events("onResult")
    }
    View(BigCloud::class) {
      Name("Cloud")
    }
  }

  private fun open(intent: Intent) = context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))

  /** Also right after the user has turned it on, before the service is there. */
  private fun isAllowed(): Boolean {
    if (AgentService.current != null) return true
    val allowed = Secure.getString(context.contentResolver, Secure.ENABLED_ACCESSIBILITY_SERVICES).orEmpty()
    val ours = ComponentName(context, AgentService::class.java)
    return allowed.split(':').any { ComponentName.unflattenFromString(it) == ours }
  }

  private fun State.forScreens() = mapOf(
    "phase" to phase.word,
    "line" to line,
    "heard" to heard.trim(),
    "said" to said.trim(),
    "isTalk" to isTalk,
    "isHeld" to isHeld,
    "canKeep" to canKeep,
    "steps" to steps.map { (text, mark) -> mapOf("text" to text, "mark" to mark.word) },
  )

  private companion object {
    const val CHANGE = "onChange"
  }
}
