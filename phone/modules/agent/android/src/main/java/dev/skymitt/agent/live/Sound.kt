package dev.skymitt.agent.live

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.os.SystemClock
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlin.math.log10
import kotlin.math.sqrt

/** Listens only between [open] and [close]. The sound goes nowhere but to `onSound`. */
internal class Microphone(private val onSound: (ByteArray, Int) -> Unit) {
  @Volatile private var recorder: AudioRecord? = null

  /** It can also close by itself, such as when Android takes it away. */
  val isOpen get() = recorder != null

  /** False if the microphone is not allowed or somebody else has it. */
  @SuppressLint("MissingPermission")
  @Synchronized
  fun open(): Boolean {
    if (isOpen) return true
    val smallest = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
    val recorder = runCatching {
      AudioRecord(
        MediaRecorder.AudioSource.VOICE_RECOGNITION, RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT,
        maxOf(smallest, PIECE * 8),
      )
    }.getOrNull() ?: return false
    val isRecording = recorder.state == AudioRecord.STATE_INITIALIZED && runCatching {
      recorder.startRecording()
      recorder.recordingState == AudioRecord.RECORDSTATE_RECORDING
    }.getOrDefault(false)
    if (!isRecording) {
      recorder.release()
      return false
    }
    this.recorder = recorder
    thread(name = "microphone") {
      val piece = ByteArray(PIECE)
      while (this.recorder === recorder) {
        val length = recorder.read(piece, 0, piece.size)
        if (length <= 0) break
        if (this.recorder === recorder) onSound(piece, length)
      }
      forget(recorder)
      runCatching { recorder.stop() }
      recorder.release()
    }
    return true
  }

  @Synchronized
  private fun forget(recorder: AudioRecord) {
    if (this.recorder === recorder) this.recorder = null
  }

  @Synchronized
  fun close() {
    recorder = null
  }

  companion object {
    const val RATE = 16_000

    /** 40 ms. */
    private const val PIECE = RATE * 2 / 25
  }
}

/** Plays the voice of the AI. */
internal class Speaker(private val onLevel: (Float) -> Unit = {}) {
  private val sounds = LinkedBlockingQueue<ByteArray>()
  @Volatile private var isClosed = false

  /** When it should be quiet, counted from the length of the sound. */
  @Volatile private var quietAt = 0L

  /** In samples since the last stop: everything that was written, and the end of the last word in it. */
  private var written = 0
  @Volatile private var lastWord = 0

  /** A stop makes the rest of the sound that is just being written worthless. */
  @Volatile private var turn = 0

  private val track = AudioTrack.Builder()
    .setAudioAttributes(VOICE)
    .setAudioFormat(
      AudioFormat.Builder()
        .setSampleRate(RATE)
        .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
        .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
        .build()
    )
    .setBufferSizeInBytes(BUFFER)
    .build()

  init {
    thread(name = "speaker") {
      while (!isClosed) {
        if (isPlaying()) {
          val sound = sounds.poll(PAUSE, TimeUnit.MILLISECONDS)
          // Android plays the last words only when its buffer is full.
          if (sound == null) write(ByteArray(BUFFER), isVoice = false) else write(sound, isVoice = true)
        } else {
          // It sleeps here for most of the day.
          onLevel(0f)
          write(sounds.take(), isVoice = true)
        }
      }
      track.release()
    }
  }

  private fun write(sound: ByteArray, isVoice: Boolean) {
    val turn = turn
    for (start in sound.indices step PIECE) {
      if (turn != this.turn || isClosed) return
      val length = minOf(PIECE, sound.size - start)
      if (isVoice) onLevel(loudness(sound, start, length))
      runCatching {
        track.play()
        track.write(sound, start, length)
      }
      synchronized(this) {
        if (turn != this.turn) return
        written += length / 2
        if (isVoice) lastWord = written
      }
    }
  }

  private fun isPlaying() = sounds.isNotEmpty() || (lastWord > 0 && lastWord > runCatching { track.playbackHeadPosition }.getOrDefault(lastWord))

  fun play(sound: ByteArray) {
    if (isClosed || sound.isEmpty()) return
    val length = sound.size * 1000L / (RATE * 2)
    quietAt = maxOf(quietAt - ECHO, SystemClock.uptimeMillis()) + length + ECHO
    sounds += sound
  }

  /** Also a moment longer, because the room still echoes. Else it would answer itself. */
  val isSpeaking: Boolean
    get() {
      val now = SystemClock.uptimeMillis()
      // It starts a little later than we write. How much depends on the phone.
      if (now < quietAt + LATEST && isPlaying()) quietAt = maxOf(quietAt, now + ECHO)
      return now < quietAt
    }

  /** Quiet at once. */
  fun stop() {
    synchronized(this) {
      turn++
      sounds.clear()
      written = 0
      lastWord = 0
      quietAt = 0
      runCatching {
        track.pause()
        track.flush()
      }
    }
    onLevel(0f)
  }

  fun close() {
    stop()
    isClosed = true
    // To wake it up.
    sounds += ByteArray(0)
  }

  companion object {
    private const val RATE = 24_000

    /** 250 ms. */
    private const val BUFFER = RATE / 2

    /** 40 ms. */
    private const val PIECE = RATE * 2 / 25
    private const val PAUSE = 120L
    private const val ECHO = 450L

    /** If the phone reports nonsense, the microphone must not stay deaf. */
    private const val LATEST = 1_500L

    val VOICE: AudioAttributes = AudioAttributes.Builder()
      .setUsage(AudioAttributes.USAGE_ASSISTANT)
      .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
      .build()
  }
}

/** Makes other apps pause their music while the user talks with us. */
internal class Quiet(context: Context) {
  private val audio = context.getSystemService(AudioManager::class.java)
  private val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
    .setAudioAttributes(Speaker.VOICE)
    .setOnAudioFocusChangeListener { change -> if (change < 0) isOurs = false }
    .build()

  @Volatile
  var isOurs = false
    private set

  /** A video or a song would sound like a wish of the user. */
  val othersPlay: Boolean
    get() = audio.activePlaybackConfigurations.any { it.audioAttributes.usage in LOUD }

  fun ask() {
    isOurs = audio.requestAudioFocus(request) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
  }

  /** The music goes on. */
  fun giveBack() {
    if (!isOurs) return
    isOurs = false
    audio.abandonAudioFocusRequest(request)
  }

  private companion object {
    val LOUD = setOf(AudioAttributes.USAGE_MEDIA, AudioAttributes.USAGE_GAME, AudioAttributes.USAGE_UNKNOWN)
  }
}

/** From 0, a quiet room, to 1, a loud voice. The sound has 16 bits. */
internal fun loudness(sound: ByteArray, start: Int, length: Int): Float {
  if (length < 2) return 0f
  var sum = 0.0
  for (i in start until start + length - 1 step 2) {
    val value = (sound[i + 1].toInt() shl 8) or (sound[i].toInt() and 0xff)
    sum += value.toDouble() * value
  }
  val average = sqrt(sum / (length / 2)) / 32_768
  return ((20 * log10(average + 1e-6) + 52) / 40).coerceIn(0.0, 1.0).toFloat()
}
