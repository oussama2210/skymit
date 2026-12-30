package dev.skymitt.agent

import dev.skymitt.agent.live.Live
import dev.skymitt.agent.live.LiveEvent
import dev.skymitt.agent.live.LiveProblem
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okio.ByteString.Companion.encodeUtf8
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/** Talks to a pretend Gemini on this computer. No key and no internet. */
class LiveTest {
  private val server = MockWebServer()
  private val client = Live.client()
  private val got = LinkedBlockingQueue<JSONObject>()
  private val events = LinkedBlockingQueue<LiveEvent>()
  private val lines = LinkedBlockingQueue<WebSocket>()

  private fun connect(): Live {
    server.enqueue(MockResponse().withWebSocketUpgrade(object : WebSocketListener() {
      override fun onOpen(webSocket: WebSocket, response: Response) = lines.put(webSocket)
      override fun onMessage(webSocket: WebSocket, text: String) = got.put(JSONObject(text))
    }))
    return Live(client, "test-key", "Be kind.", server.url("/live").toString()) { _, event -> events.put(event) }
  }

  private fun <T> LinkedBlockingQueue<T>.next(): T = poll(5, TimeUnit.SECONDS) ?: throw AssertionError("nothing came")

  @After fun close() {
    client.dispatcher.executorService.shutdownNow()
    server.shutdown()
  }

  @Test fun wordsBeforeItIsReadyAreNotLost() {
    val live = connect()
    live.say("hello")
    live.hear(byteArrayOf(1, 2, 3, 4), 2)
    assertTrue(got.next().has("setup"))
    val google = lines.next()
    assertEquals(null, got.poll(200, TimeUnit.MILLISECONDS))

    google.send("""{"setupComplete":{}}""".encodeUtf8())
    assertEquals(LiveEvent.Ready, events.next())
    assertTrue(got.next().getJSONObject("clientContent").getBoolean("turnComplete"))
    assertEquals("AQI=", got.next().getJSONObject("realtimeInput").getJSONObject("audio").getString("data"))

    // The key is in a header, never in the address.
    val request = server.takeRequest()
    assertEquals("test-key", request.getHeader("x-goog-api-key"))
    assertFalse("test-key" in request.requestUrl.toString())
  }

  @Test fun readsWhatGeminiSays() {
    connect()
    val google = lines.next()
    google.send(
      """{"serverContent":{"inputTranscription":{"text":"open the clock"},"outputTranscription":{"text":"Sure"},
        "modelTurn":{"parts":[{"inlineData":{"mimeType":"audio/pcm","data":"AQI="}}]}},
        "toolCall":{"functionCalls":[{"id":"7","name":"do","args":{"steps":["open Clock"]}}]}}"""
    )
    google.send("""{"serverContent":{"turnComplete":true}}""")
    assertEquals(LiveEvent.Heard("open the clock"), events.next())
    assertEquals(LiveEvent.Said("Sure"), events.next())
    assertEquals(listOf<Byte>(1, 2), (events.next() as LiveEvent.Voice).sound.toList())
    val call = events.next() as LiveEvent.Call
    assertEquals("open Clock", call.args.getJSONArray("steps").getString(0))
    assertEquals(LiveEvent.TurnOver, events.next())
  }

  @Test fun saysWhyItEnded() {
    connect()
    lines.next().close(1008, "You exceeded your current quota")
    assertEquals(LiveEvent.Gone(LiveProblem.NO_QUOTA), events.next())
  }

  @Test fun saysThatTheKeyIsWrong() {
    server.enqueue(MockResponse().setResponseCode(403))
    Live(client, "bad", "", server.url("/live").toString()) { _, event -> events.put(event) }
    assertEquals(LiveEvent.Gone(LiveProblem.WRONG_KEY), events.next())
  }
}
