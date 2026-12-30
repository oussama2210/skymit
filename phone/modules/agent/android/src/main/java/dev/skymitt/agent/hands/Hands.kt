package dev.skymitt.agent.hands

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.content.Intent
import android.graphics.Path
import android.graphics.Rect
import android.net.Uri
import android.os.Bundle
import android.os.SystemClock
import android.text.InputType
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction
import android.view.inputmethod.EditorInfo
import dev.skymitt.agent.core.Box
import dev.skymitt.agent.core.Button
import dev.skymitt.agent.core.Find
import dev.skymitt.agent.core.Permit
import dev.skymitt.agent.core.Role
import dev.skymitt.agent.core.ScreenView
import dev.skymitt.agent.core.Shows
import dev.skymitt.agent.core.Step
import dev.skymitt.agent.core.Target
import dev.skymitt.agent.core.Touch
import dev.skymitt.agent.core.Way
import dev.skymitt.agent.eyes.Eyes
import dev.skymitt.agent.safety.Letters
import dev.skymitt.agent.safety.Words
import dev.skymitt.agent.service.AgentService
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.coroutines.resume

/** What the AI is told about a step that did not work. */
internal class CannotDo(message: String) : Exception(message)

/** Touches the screen. Accepts nothing but a [Permit], and asks it again before every touch. */
internal class Hands(
  private val service: AgentService,
  private val eyes: Eyes,
  private val shows: Shows,
) {
  /** Throws [CannotDo] if it did not work, or if the user stopped it. */
  suspend fun perform(permit: Permit, screen: ScreenView) {
    val step = permit.use(SystemClock.uptimeMillis()) ?: throw CannotDo(STOPPED)
    when (step) {
      is Step.Open -> open(step.app)
      is Step.Go -> service.startActivity(
        Intent(Intent.ACTION_VIEW, Uri.parse(step.address)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      )
      is Step.Tap -> tap(permit, step, screen)
      is Step.Write -> write(permit, step.text)
      is Step.Type -> type(permit, step.text)
      is Step.Press -> press(permit, step.button)
      is Step.Scroll -> repeat(step.times) { scroll(permit, step.way, screen) }
      is Step.ScrollTo -> scrollTo(permit, step.name)
      is Step.Swipe -> {
        val box = fresh(permit).box()
        swipe(permit, box, step.way)
      }
      is Step.Wait -> delay((step.seconds * 1000).toLong())
      is Step.WaitFor -> waitFor(permit, step.text)
    }
  }

  // ---- Finding it again

  /** The thing that the gate has judged, if it is still the same and still there. */
  private fun fresh(permit: Permit): AccessibilityNodeInfo {
    val item = permit.item ?: throw CannotDo("nothing is there")
    val node = eyes.node(item.number) ?: throw CannotDo("#${item.number} is only a text")
    val id = node.viewIdResourceName
    val label = node.contentDescription?.toString()
    // The text of a field may change at any time. That of a button is its name.
    fun text() = if (item.role == Role.FIELD) null else node.text?.toString()
    val text = text()
    if (!node.refresh() || !node.isVisibleToUser || node.viewIdResourceName != id ||
      node.contentDescription?.toString() != label || text() != text
    ) throw CannotDo("the screen has changed since the last look")
    return node
  }

  private fun AccessibilityNodeInfo.box(): Box {
    val rect = Rect().also(::getBoundsInScreen)
    return Box(rect.left, rect.top, rect.right, rect.bottom)
  }

  // ---- Touching

  private suspend fun tap(permit: Permit, step: Step.Tap, screen: ScreenView) {
    val target = step.target
    if (target is Target.Place) {
      val x = target.x * screen.width / 1000
      val y = target.y * screen.height / 1000
      return touch(permit, x, y, x, y, if (step.isLong) LONG else SHORT)
    }
    val item = permit.item
    if (item != null && item.role == Role.TEXT) {
      return touch(permit, item.box.centerX, item.box.centerY, item.box.centerX, item.box.centerY, if (step.isLong) LONG else SHORT)
    }
    val node = fresh(permit)
    val box = node.box()
    shows.touch(Touch(box.centerX, box.centerY, isLong = step.isLong))
    val action = if (step.isLong) AccessibilityNodeInfo.ACTION_LONG_CLICK else AccessibilityNodeInfo.ACTION_CLICK
    val hasAction = if (step.isLong) node.isLongClickable else node.isClickable
    if (!permit.isLive) throw CannotDo(STOPPED)
    // "False" means that the app did not take it, so a real touch is no second one.
    if (hasAction && node.performAction(action)) return
    touch(permit, box.centerX, box.centerY, box.centerX, box.centerY, if (step.isLong) LONG else SHORT)
  }

  private suspend fun touch(permit: Permit, x: Int, y: Int, toX: Int, toY: Int, millis: Long) {
    shows.touch(Touch(x, y, toX, toY, isLong = millis == LONG))
    val path = Path().apply {
      moveTo(x.coerceAtLeast(0).toFloat(), y.coerceAtLeast(0).toFloat())
      if (x != toX || y != toY) lineTo(toX.coerceAtLeast(0).toFloat(), toY.coerceAtLeast(0).toFloat())
    }
    val gesture = GestureDescription.Builder().addStroke(GestureDescription.StrokeDescription(path, 0, millis)).build()
    if (!permit.isLive) throw CannotDo(STOPPED)
    val isDone = withTimeoutOrNull(millis + 1_500) {
      suspendCancellableCoroutine { waiting ->
        val callback = object : AccessibilityService.GestureResultCallback() {
          override fun onCompleted(gesture: GestureDescription) = waiting.resume(true)
          override fun onCancelled(gesture: GestureDescription) = waiting.resume(false)
        }
        if (!service.dispatchGesture(gesture, callback, null)) waiting.resume(false)
      }
    }
    if (isDone != true) throw CannotDo("the touch was interrupted, maybe by the user")
  }

  private suspend fun swipe(permit: Permit, box: Box, way: Way) = drag(box, way).let { touch(permit, it.x, it.y, it.toX, it.toY, SWIPE) }

  /** The way of the finger across the middle of a thing. */
  private fun drag(box: Box, way: Way): Touch {
    val dx = (box.right - box.left) * 35 / 100
    val dy = (box.bottom - box.top) * 35 / 100
    val (x, y) = box.centerX to box.centerY
    return when (way) {
      Way.UP -> Touch(x, y + dy, x, y - dy)
      Way.DOWN -> Touch(x, y - dy, x, y + dy)
      Way.LEFT -> Touch(x + dx, y, x - dx, y)
      Way.RIGHT -> Touch(x - dx, y, x + dx, y)
    }
  }

  // ---- Scrolling

  private suspend fun scroll(permit: Permit, way: Way, screen: ScreenView) {
    if (!permit.isLive) throw CannotDo(STOPPED)
    val biggest = screen.items.filter { it.canScroll }
      .maxByOrNull { (it.box.right - it.box.left).toLong() * (it.box.bottom - it.box.top) }
    val node = (permit.item ?: biggest)?.let { eyes.node(it.number) }?.takeIf { it.refresh() }
    val actions = when (way) {
      Way.DOWN -> listOf(AccessibilityAction.ACTION_SCROLL_DOWN, AccessibilityAction.ACTION_SCROLL_FORWARD)
      Way.UP -> listOf(AccessibilityAction.ACTION_SCROLL_UP, AccessibilityAction.ACTION_SCROLL_BACKWARD)
      Way.LEFT -> listOf(AccessibilityAction.ACTION_SCROLL_LEFT)
      Way.RIGHT -> listOf(AccessibilityAction.ACTION_SCROLL_RIGHT)
    }
    val action = actions.firstOrNull { node?.actionList?.contains(it) == true }
    // The finger moves the page the other way.
    val page = node?.box() ?: Box(0, screen.height / 5, screen.width, screen.height * 4 / 5)
    val finger = drag(
      page,
      when (way) {
        Way.DOWN -> Way.UP
        Way.UP -> Way.DOWN
        Way.LEFT -> Way.RIGHT
        Way.RIGHT -> Way.LEFT
      },
    )
    if (action != null) {
      shows.touch(finger)
      if (!permit.isLive) throw CannotDo(STOPPED)
      if (node!!.performAction(action.id)) return service.waitUntilQuiet()
    }
    touch(permit, finger.x, finger.y, finger.toX, finger.toY, SWIPE)
    service.waitUntilQuiet()
  }

  private suspend fun scrollTo(permit: Permit, name: String) {
    var screen = eyes.look()
    repeat(MOST_SCROLLS) {
      if (Find.shows(name, screen)) return
      scroll(permit, Way.DOWN, screen)
      val next = eyes.look()
      if (next.items.map { it.number } == screen.items.map { it.number }) throw CannotDo("the end came, and “$name” was not there")
      screen = next
    }
    if (!Find.shows(name, screen)) throw CannotDo("“$name” did not come after $MOST_SCROLLS pages")
  }

  private suspend fun waitFor(permit: Permit, text: String) {
    val end = SystemClock.uptimeMillis() + WAIT_LIMIT
    while (!Find.shows(text, eyes.look())) {
      if (!permit.isLive) throw CannotDo(STOPPED)
      if (SystemClock.uptimeMillis() > end) throw CannotDo("“$text” did not come in ${WAIT_LIMIT / 1000} seconds")
      delay(200)
    }
  }

  // ---- Writing

  private suspend fun write(permit: Permit, text: String) {
    val node = fresh(permit)
    if (node.isPassword) throw CannotDo(SECRET)
    shows.write(node.box())
    if (!permit.isLive) throw CannotDo(STOPPED)
    node.performAction(AccessibilityNodeInfo.ACTION_FOCUS)
    if (setText(node, text)) return
    // Some apps only listen to a keyboard.
    val box = node.box()
    touch(permit, box.centerX, box.centerY, box.centerX, box.centerY, SHORT)
    val keyboard = keyboard() ?: throw CannotDo("this field takes no text")
    if (!permit.isLive) throw CannotDo(STOPPED)
    keyboard.performContextMenuAction(android.R.id.selectAll)
    keyboard.commitText(text, 1, null)
  }

  private suspend fun type(permit: Permit, text: String) {
    val keyboard = keyboard()
    if (!permit.isLive) throw CannotDo(STOPPED)
    if (keyboard != null) return keyboard.commitText(text, 1, null)
    val item = permit.item ?: throw CannotDo("no field has the cursor. Use write Field = text")
    val node = fresh(permit)
    if (node.isPassword) throw CannotDo(SECRET)
    if (!setText(node, item.value + text)) throw CannotDo("this field takes no text")
  }

  private fun setText(node: AccessibilityNodeInfo, text: String): Boolean {
    val arguments = Bundle().apply {
      putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text)
    }
    return node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, arguments) && node.refresh() &&
      Letters.simple(text) in Letters.simple(node.text?.toString().orEmpty())
  }

  /** Our line to the field with the cursor. Never for a secret. */
  private suspend fun keyboard() = withTimeoutOrNull(KEYBOARD_LIMIT) {
    val input = service.inputMethod ?: return@withTimeoutOrNull null
    while (!input.currentInputStarted) delay(30)
    val field = input.currentInputEditorInfo
    if (field == null || isSecret(field)) throw CannotDo(SECRET)
    input.currentInputConnection
  }

  private fun isSecret(field: EditorInfo): Boolean {
    val kind = field.inputType and InputType.TYPE_MASK_CLASS
    val variation = field.inputType and InputType.TYPE_MASK_VARIATION
    val isPassword = when (kind) {
      InputType.TYPE_CLASS_TEXT -> variation == InputType.TYPE_TEXT_VARIATION_PASSWORD ||
        variation == InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD ||
        variation == InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD
      InputType.TYPE_CLASS_NUMBER -> variation == InputType.TYPE_NUMBER_VARIATION_PASSWORD
      else -> false
    }
    return isPassword || listOf(field.hintText, field.label, field.fieldName).any { Words.isSecretField(it?.toString().orEmpty()) }
  }

  // ---- Buttons and apps

  private suspend fun press(permit: Permit, button: Button) {
    if (!permit.isLive) throw CannotDo(STOPPED)
    val isDone = when (button) {
      Button.BACK -> service.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK)
      Button.HOME -> service.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
      Button.RECENTS -> service.performGlobalAction(AccessibilityService.GLOBAL_ACTION_RECENTS)
      Button.NOTIFICATIONS -> service.performGlobalAction(AccessibilityService.GLOBAL_ACTION_NOTIFICATIONS)
      Button.ENTER -> enter(permit)
    }
    if (!isDone) throw CannotDo("this button did nothing")
  }

  private suspend fun enter(permit: Permit): Boolean {
    val node = permit.item?.let { eyes.node(it.number) }?.takeIf { it.refresh() }
    if (node?.performAction(AccessibilityAction.ACTION_IME_ENTER.id) == true) return true
    val input = service.inputMethod?.takeIf { it.currentInputStarted } ?: return false
    val action = (input.currentInputEditorInfo?.imeOptions ?: 0) and EditorInfo.IME_MASK_ACTION
    input.currentInputConnection?.performEditorAction(action) ?: return false
    return true
  }

  private fun open(name: String) {
    val packages = service.packageManager
    val launcher = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
    val apps = packages.queryIntentActivities(launcher, 0)
      .map { it.loadLabel(packages).toString() to it.activityInfo }
      .sortedBy { it.first.length }
    val wanted = Letters.simple(name)
    val app = apps.firstOrNull { Letters.simple(it.first) == wanted }
      ?: apps.firstOrNull { Letters.simple(it.first).startsWith("$wanted ") }
      ?: apps.firstOrNull { " $wanted " in " ${Letters.simple(it.first)} " }
      ?: throw CannotDo("there is no app “$name”. These are here: " + apps.map { it.first }.distinct().sorted().joinToString(", "))
    val start = Intent(launcher)
      .setClassName(app.second.packageName, app.second.name)
      .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED)
    service.startActivity(start)
  }

  companion object {
    const val STOPPED = "the user stopped the task"
    private const val SECRET = "this field is for a password or a bank card. The user types that alone"
    private const val SHORT = 50L
    private const val LONG = 700L
    private const val SWIPE = 300L
    private const val MOST_SCROLLS = 12
    private const val WAIT_LIMIT = 10_000L
    private const val KEYBOARD_LIMIT = 1_000L
  }
}
