package dev.skymitt.agent.keys

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import dev.skymitt.agent.core.Kept
import org.json.JSONArray
import org.json.JSONObject
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** How the user wants it to work. */
internal enum class Mode(val word: String) {
  /** It does the steps. */
  DO("do"),

  /** It shows where, and the user does them. */
  SHOW("show");

  companion object {
    fun of(word: String?) = entries.firstOrNull { it.word == word } ?: DO
  }
}

/** What the user has chosen. The Gemini key is encrypted with a key that never leaves Android's Keystore. */
internal class Settings(context: Context) {
  private val store = context.applicationContext.getSharedPreferences("agent", Context.MODE_PRIVATE)

  var mode: Mode
    get() = Mode.of(store.getString("mode", null))
    set(value) = store.edit().putString("mode", value.word).apply()

  /** It asks back, tells what it does, and listens for an answer. Else it only works and says when it is done. */
  var talks: Boolean
    get() = store.getBoolean("talks", true)
    set(value) = store.edit().putBoolean("talks", value).apply()

  /** The tasks that the user kept, the newest first. */
  val kept: List<Kept>
    get() = runCatching {
      val all = JSONArray(store.getString(KEPT, "[]"))
      List(all.length()) { i ->
        val steps = all.getJSONObject(i).getJSONArray("steps")
        Kept(all.getJSONObject(i).getString("name"), List(steps.length()) { steps.getString(it) })
      }
    }.getOrDefault(emptyList())

  fun keep(task: Kept) = save((listOf(task) + kept.filter { it.name != task.name }).take(MOST_KEPT))

  fun forget(name: String) = save(kept.filter { it.name != name })

  private fun save(tasks: List<Kept>) {
    val all = tasks.map { JSONObject().put("name", it.name).put("steps", JSONArray(it.steps)) }
    store.edit().putString(KEPT, JSONArray(all).toString()).apply()
  }

  val hasKey get() = store.contains(KEY)

  /** Null if there is none, or if Android cannot read it any more. */
  fun key(): String? = runCatching {
    val (iv, secret) = store.getString(KEY, null)!!.split(':').map { Base64.decode(it, Base64.NO_WRAP) }
    val cipher = Cipher.getInstance(CIPHER).apply { init(Cipher.DECRYPT_MODE, master(), GCMParameterSpec(128, iv)) }
    String(cipher.doFinal(secret))
  }.getOrNull()

  fun saveKey(key: String) {
    val cipher = Cipher.getInstance(CIPHER).apply { init(Cipher.ENCRYPT_MODE, master()) }
    val parts = listOf(cipher.iv, cipher.doFinal(key.toByteArray()))
    store.edit().putString(KEY, parts.joinToString(":") { Base64.encodeToString(it, Base64.NO_WRAP) }).apply()
  }

  fun deleteKey() = store.edit().remove(KEY).apply()

  private fun master(): SecretKey {
    val keys = KeyStore.getInstance(ANDROID).apply { load(null) }
    (keys.getKey(MASTER, null) as? SecretKey)?.let { return it }
    val purpose = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
    val about = KeyGenParameterSpec.Builder(MASTER, purpose)
      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
      .setKeySize(256)
      .build()
    return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID).apply { init(about) }.generateKey()
  }

  private companion object {
    const val KEY = "gemini"
    const val KEPT = "kept"
    const val MOST_KEPT = 20
    const val MASTER = "skymitt"
    const val ANDROID = "AndroidKeyStore"
    const val CIPHER = "AES/GCM/NoPadding"
  }
}
