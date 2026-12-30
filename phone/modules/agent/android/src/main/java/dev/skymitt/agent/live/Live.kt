package dev.skymitt.agent.live

import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import org.json.JSONArray
import org.json.JSONObject
import java.util.Base64
import java.util.concurrent.TimeUnit

internal enum class LiveProblem { NO_CONNECTION, WRONG_KEY, NO_QUOTA, ENDED, REFUSED }

/** What comes from the AI. It arrives on a thread of its own, one after the other. */
internal sealed interface LiveEvent {
  data object Ready : LiveEvent
  data class Heard(val words: String) : LiveEvent
  data class Said(val words: String) : LiveEvent
  class Voice(val sound: ByteArray) : LiveEvent
  data class Call(val id: String, val name: String, val args: JSONObject) : LiveEvent
  data class Cancelled(val ids: Set<String>) : LiveEvent
  /** The user spoke while the AI did. */
  data object Interrupted : LiveEvent
  data object TurnOver : LiveEvent
  data class Gone(val why: LiveProblem, val says: String = "") : LiveEvent
}

/**
 * One conversation with Gemini Live, as in `crates/brain/src/live.rs`. The
 * protocol is described at https://ai.google.dev/api/live.
 */
internal class Live(
  private val client: OkHttpClient,
  key: String,
  instructions: String,
  /** Another one only in the tests. */
  address: String = ADDRESS,
  private val onEvent: (Live, LiveEvent) -> Unit,
) {
  private val waiting = ArrayDeque<String>()
  private var isReady = false

  @Volatile
  var isGone = false
    private set

  /** Google said that it will close the connection, or the conversation got long. */
  @Volatile
  var isWorn = false
    private set

  private val socket: WebSocket

  init {
    val request = Request.Builder().url(address)
      // Never in the address, because addresses end up in messages and logs.
      .header("x-goog-api-key", key)
      .build()
    socket = client.newWebSocket(request, Listener())
    socket.send(setup(instructions).toString())
  }

  fun close() {
    isGone = true
    socket.close(1000, null)
  }

  /** What the user does not say aloud. With `isOver`, the AI answers it. */
  fun say(text: String, picture: ByteArray? = null, isOver: Boolean = true) {
    val parts = JSONArray()
    if (picture != null) parts.put(inline(picture))
    parts.put(JSONObject().put("text", text))
    val turn = JSONObject().put("role", "user").put("parts", parts)
    send(JSONObject().put("clientContent", JSONObject().put("turns", JSONArray().put(turn)).put("turnComplete", isOver)))
  }

  fun hear(sound: ByteArray, length: Int) {
    val audio = JSONObject()
      .put("mimeType", "audio/pcm;rate=${Microphone.RATE}")
      .put("data", Base64.getEncoder().encodeToString(sound.copyOf(length)))
    send(JSONObject().put("realtimeInput", JSONObject().put("audio", audio)))
  }

  fun endOfSound() = send(JSONObject().put("realtimeInput", JSONObject().put("audioStreamEnd", true)))

  /** With `isQuiet`, the AI says nothing about it. */
  fun answer(call: LiveEvent.Call, result: String, picture: ByteArray? = null, isQuiet: Boolean = false) {
    val answer = JSONObject()
      .put("id", call.id)
      .put("name", call.name)
      .put("response", JSONObject().put("result", result))
      .put("scheduling", if (isQuiet) "SILENT" else "INTERRUPT")
    if (picture != null) answer.put("parts", JSONArray().put(inline(picture)))
    send(JSONObject().put("toolResponse", JSONObject().put("functionResponses", JSONArray().put(answer))))
  }

  private fun inline(picture: ByteArray) = JSONObject().put(
    "inlineData",
    JSONObject().put("mimeType", "image/jpeg").put("data", Base64.getEncoder().encodeToString(picture)),
  )

  /** What is sent before the AI is ready waits, so no word of the user is lost. */
  @Synchronized
  private fun send(message: JSONObject) {
    if (isReady) socket.send(message.toString()) else if (waiting.size < MOST_WAITING) waiting += message.toString()
  }

  @Synchronized
  private fun becomeReady() {
    waiting.forEach(socket::send)
    waiting.clear()
    isReady = true
  }

  private fun gone(why: LiveProblem, says: String = "") {
    if (isGone) return
    isGone = true
    onEvent(this, LiveEvent.Gone(why, says))
  }

  private fun note(text: String) {
    val message = runCatching { JSONObject(text) }.getOrNull() ?: return
    if (message.has("setupComplete")) {
      becomeReady()
      onEvent(this, LiveEvent.Ready)
    }
    if (message.has("goAway")) isWorn = true
    if ((message.optJSONObject("usageMetadata")?.optLong("promptTokenCount") ?: 0) > LONGEST_TALK) isWorn = true

    // Before the calls, because a message can have both.
    message.optJSONObject("serverContent")?.let(::noteContent)
    message.optJSONObject("toolCallCancellation")?.optJSONArray("ids")?.let { ids ->
      onEvent(this, LiveEvent.Cancelled(List(ids.length()) { ids.getString(it) }.toSet()))
    }
    val calls = message.optJSONObject("toolCall")?.optJSONArray("functionCalls") ?: return
    for (i in 0 until calls.length()) {
      val call = calls.getJSONObject(i)
      onEvent(this, LiveEvent.Call(call.optString("id"), call.optString("name"), call.optJSONObject("args") ?: JSONObject()))
    }
  }

  private fun noteContent(content: JSONObject) {
    fun words(name: String) = content.optJSONObject(name)?.optString("text").orEmpty()
    if (content.optBoolean("interrupted")) onEvent(this, LiveEvent.Interrupted)
    words("inputTranscription").let { if (it.isNotEmpty()) onEvent(this, LiveEvent.Heard(it)) }
    words("outputTranscription").let { if (it.isNotEmpty()) onEvent(this, LiveEvent.Said(it)) }
    val parts = content.optJSONObject("modelTurn")?.optJSONArray("parts")
    for (i in 0 until (parts?.length() ?: 0)) {
      val data = parts!!.optJSONObject(i)?.optJSONObject("inlineData")?.optString("data").orEmpty()
      if (data.isNotEmpty()) onEvent(this, LiveEvent.Voice(Base64.getDecoder().decode(data)))
    }
    // With thinking, one answer has several turns.
    val isOver = content.optBoolean("turnComplete") && content.optString("interactionStatus") != "IN_PROGRESS"
    if (isOver) onEvent(this, LiveEvent.TurnOver)
  }

  private inner class Listener : WebSocketListener() {
    override fun onMessage(webSocket: WebSocket, text: String) = note(text)

    // The service sends its text as bytes.
    override fun onMessage(webSocket: WebSocket, bytes: ByteString) = note(bytes.utf8())

    override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
      webSocket.close(1000, null)
      val why = problem(reason)
      gone(why, if (why == LiveProblem.REFUSED) reason.take(200) else "")
    }

    override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) = gone(
      when (response?.code) {
        null -> LiveProblem.NO_CONNECTION
        400, 401, 403 -> LiveProblem.WRONG_KEY
        402, 429 -> LiveProblem.NO_QUOTA
        else -> LiveProblem.REFUSED
      }
    )
  }

  companion object {
    /** The user liked it on Windows. Another one needs the user's yes. */
    const val MODEL = "gemini-live-1"
    private const val HOST = "https://generativelanguage.googleapis.com"
    private const val ADDRESS = "$HOST/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent"
    private const val MOST_WAITING = 500

    /** In tokens. Longer conversations get slow and expensive. */
    private const val LONGEST_TALK = 60_000L

    /** How long the user has to be quiet until the sentence counts as over. */
    private const val END_OF_SPEECH = 600

    fun client(): OkHttpClient = OkHttpClient.Builder()
      .connectTimeout(8, TimeUnit.SECONDS)
      .pingInterval(20, TimeUnit.SECONDS)
      .build()

    /** Null if Google accepts the key. Waits for the network. */
    fun problemWith(client: OkHttpClient, key: String): LiveProblem? {
      val request = Request.Builder().url("$HOST/v1beta/models?pageSize=1").header("x-goog-api-key", key).build()
      val code = runCatching { client.newCall(request).execute().use { it.code } }.getOrNull()
      return when (code) {
        200 -> null
        null -> LiveProblem.NO_CONNECTION
        429 -> LiveProblem.NO_QUOTA
        400, 401, 403 -> LiveProblem.WRONG_KEY
        else -> LiveProblem.REFUSED
      }
    }

    fun problem(reason: String): LiveProblem {
      val text = reason.lowercase()
      fun says(vararg words: String) = words.any { it in text }
      return when {
        says("api key", "api_key", "unauthenticated", "credential") -> LiveProblem.WRONG_KEY
        says("quota", "billing", "rate limit", "exhausted", "credit") -> LiveProblem.NO_QUOTA
        text.isEmpty() || says("inactivity", "deadline", "session", "unavailable", "internal error", "try again") -> LiveProblem.ENDED
        else -> LiveProblem.REFUSED
      }
    }

    fun setup(instructions: String): JSONObject {
      fun parameters(name: String, type: JSONObject, isNeeded: Boolean) = JSONObject()
        .put("type", "OBJECT")
        .put("properties", JSONObject().put(name, type))
        .put("required", JSONArray().apply { if (isNeeded) put(name) })

      val steps = JSONObject().put("type", "ARRAY").put("items", JSONObject().put("type", "STRING"))
      val tools = JSONArray()
        .put(
          JSONObject().put("name", "do")
            .put("description", "Does steps on the user's phone, in this order. The result says what changed on the screen.")
            .put("parameters", parameters("steps", steps, isNeeded = true))
            // Else a call that waits for the user would block the conversation.
            .put("behavior", "NON_BLOCKING")
        )
        .put(
          JSONObject().put("name", "look")
            .put("description", "Shows everything on the screen again, by name. With picture, also as a picture.")
            .put("parameters", parameters("picture", JSONObject().put("type", "BOOLEAN"), isNeeded = false))
            .put("behavior", "NON_BLOCKING")
        )
      val hearing = JSONObject()
        // A door or a keyboard is no speech.
        .put("startOfSpeechSensitivity", "START_SENSITIVITY_LOW")
        .put("silenceDurationMs", END_OF_SPEECH)
      val setup = JSONObject()
        .put("model", "models/$MODEL")
        .put("generationConfig", JSONObject().put("responseModalities", JSONArray().put("AUDIO")))
        .put("systemInstruction", JSONObject().put("parts", JSONArray().put(JSONObject().put("text", instructions))))
        .put("tools", JSONArray().put(JSONObject().put("functionDeclarations", tools)))
        .put("inputAudioTranscription", JSONObject())
        .put("outputAudioTranscription", JSONObject())
        .put("realtimeInputConfig", JSONObject().put("automaticActivityDetection", hearing))
        // Without it, a conversation with pictures ends after 2 minutes.
        .put("contextWindowCompression", JSONObject().put("slidingWindow", JSONObject()))
      return JSONObject().put("setup", setup)
    }
  }
}
