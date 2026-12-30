package dev.skymitt.agent.keys

import android.content.Context
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import dev.skymitt.agent.R
import dev.skymitt.agent.live.Live
import dev.skymitt.agent.live.LiveProblem
import expo.modules.kotlin.AppContext
import expo.modules.kotlin.viewevent.EventDispatcher
import expo.modules.kotlin.views.ExpoView
import kotlin.concurrent.thread

/**
 * The field for the Gemini key. It belongs to Kotlin, so the key never reaches
 * JavaScript. The screens only learn if Google accepted it.
 */
class KeyField(context: Context, appContext: AppContext) : ExpoView(context, appContext) {
  private val onResult by EventDispatcher<Map<String, String>>()
  private val density = resources.displayMetrics.density
  private val isDark = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES

  private val field = EditText(context).apply {
    hint = context.getString(R.string.agent_key_hint)
    inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
    importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
    isSaveEnabled = false
    setSingleLine()
    setTextColor(if (isDark) Color.WHITE else Color.BLACK)
    setHintTextColor(if (isDark) 0xFFA9C6D3.toInt() else 0xFF355766.toInt())
    background = round(if (isDark) 0x26FFFFFF else 0x14000000)
    setPadding(dp(18), 0, dp(18), 0)
  }
  private val button = TextView(context).apply {
    text = context.getString(R.string.agent_key_save)
    textSize = 16f
    typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    gravity = Gravity.CENTER
    setTextColor(Color.WHITE)
    background = round(0xFF0F6FC6.toInt())
    setPadding(dp(22), 0, dp(22), 0)
    setOnClickListener { save() }
  }

  init {
    val row = LinearLayout(context).apply {
      gravity = Gravity.CENTER_VERTICAL
      addView(field, LinearLayout.LayoutParams(0, LayoutParams.MATCH_PARENT, 1f))
      addView(button, LinearLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT).apply { marginStart = dp(8) })
    }
    addView(row, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
  }

  private fun dp(value: Int) = (value * density).toInt()

  private fun round(color: Int) = GradientDrawable().apply {
    setColor(color)
    cornerRadius = dp(28).toFloat()
  }

  private fun save() {
    val key = field.text.toString().trim()
    if (key.isEmpty()) return
    // Other characters cannot be sent, and no key has them.
    if (!key.all { it in '!'..'~' }) return tell(LiveProblem.WRONG_KEY)
    button.isEnabled = false
    onResult(mapOf("result" to "checking"))
    thread(name = "key") {
      val client = Live.client()
      val problem = Live.problemWith(client, key)
      client.dispatcher.executorService.shutdown()
      // A key that is only used up today is still the right one.
      if (problem == null || problem == LiveProblem.NO_QUOTA) Settings(context).saveKey(key)
      post {
        button.isEnabled = true
        if (problem == null) field.text.clear()
        tell(problem)
      }
    }
  }

  private fun tell(problem: LiveProblem?) = onResult(
    mapOf(
      "result" to when (problem) {
        null -> "saved"
        LiveProblem.NO_QUOTA -> "usedUp"
        LiveProblem.WRONG_KEY -> "wrong"
        LiveProblem.NO_CONNECTION, LiveProblem.ENDED -> "offline"
        LiveProblem.REFUSED -> "refused"
      }
    )
  )
}
