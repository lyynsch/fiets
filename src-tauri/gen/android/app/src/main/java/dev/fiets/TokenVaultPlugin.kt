package dev.fiets

import android.app.Activity
import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import app.tauri.Logger
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private const val KEYSTORE = "AndroidKeyStore"
private const val KEY_ALIAS = "intervals.icu token"
private const val TRANSFORMATION = "AES/GCM/NoPadding"
private const val TAG_BITS = 128
private const val PREFERENCES = "token-vault"
private const val TOKEN = "intervals.icu"

@InvokeArg
class SaveTokenArgs {
  lateinit var token: String
  /** Which token: none for the intervals.icu one, kept under its old name */
  var name: String? = null
}

@InvokeArg
class TokenNameArgs {
  var name: String? = null
}

/**
 * Keeps Fiets's tokens, each under its name: the intervals.icu token (no name) and the cloud
 * storage's for syncing (src-tauri/src/app/android.rs calls it): encrypted with an AES
 * key that never leaves the Android Keystore, in preferences only Fiets can read. A backup
 * restored on another device carries the preferences but not the key; the token can't be read
 * then, so it is dropped and the rider connects again.
 */
@TauriPlugin
class TokenVaultPlugin(private val activity: Activity) : Plugin(activity) {
  /** Answers `{ token }`, or `{}` without one. */
  @Command
  fun loadToken(invoke: Invoke) {
    val key = invoke.parseArgs(TokenNameArgs::class.java).name ?: TOKEN
    val answer = JSObject()
    val stored = preferences().getString(key, null)
    if (stored != null) {
      try {
        answer.put("token", decrypt(stored))
      } catch (e: Exception) {
        Logger.error("The stored token can't be read, dropping it: ${e.message}")
        preferences().edit().remove(key).commit()
      }
    }
    invoke.resolve(answer)
  }

  @Command
  fun saveToken(invoke: Invoke) {
    val args = invoke.parseArgs(SaveTokenArgs::class.java)
    try {
      if (!preferences().edit().putString(args.name ?: TOKEN, encrypt(args.token)).commit()) {
        invoke.reject("The token could not be written.")
        return
      }
      invoke.resolve()
    } catch (e: Exception) {
      invoke.reject("The token could not be encrypted: ${e.message}")
    }
  }

  /** Deleting a token that isn't there is fine. */
  @Command
  fun deleteToken(invoke: Invoke) {
    val key = invoke.parseArgs(TokenNameArgs::class.java).name ?: TOKEN
    if (preferences().edit().remove(key).commit()) {
      invoke.resolve()
    } else {
      invoke.reject("The token could not be deleted.")
    }
  }

  private fun preferences(): SharedPreferences =
    activity.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE)

  /** `iv:ciphertext`, each in Base64. */
  private fun encrypt(token: String): String {
    val cipher = Cipher.getInstance(TRANSFORMATION)
    cipher.init(Cipher.ENCRYPT_MODE, key())
    val sealed = cipher.doFinal(token.toByteArray(Charsets.UTF_8))
    return "${base64(cipher.iv)}:${base64(sealed)}"
  }

  private fun decrypt(stored: String): String {
    val (iv, sealed) = stored.split(':', limit = 2).map { Base64.decode(it, Base64.NO_WRAP) }
    val cipher = Cipher.getInstance(TRANSFORMATION)
    cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(TAG_BITS, iv))
    return String(cipher.doFinal(sealed), Charsets.UTF_8)
  }

  private fun key(): SecretKey {
    val keyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }
    (keyStore.getKey(KEY_ALIAS, null) as SecretKey?)?.let { return it }
    val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
    generator.init(
      KeyGenParameterSpec.Builder(
        KEY_ALIAS,
        KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
      )
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .setKeySize(256)
        .build()
    )
    return generator.generateKey()
  }

  private fun base64(bytes: ByteArray) = Base64.encodeToString(bytes, Base64.NO_WRAP)
}
