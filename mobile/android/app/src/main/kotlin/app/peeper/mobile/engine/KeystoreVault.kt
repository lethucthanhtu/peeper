package app.peeper.mobile.engine

import android.annotation.SuppressLint
import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import uniffi.camdeck_mobile.SecretVault
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The engine's secret store. Values are encrypted with an AES-256/GCM key that lives in the
 * Android Keystore and never leaves it; only the ciphertext (IV + data, base64) is kept in
 * SharedPreferences. The entry name is bound into the ciphertext as associated data, so a value
 * cannot be moved to another entry.
 *
 * Callbacks arrive on engine threads. Failures are swallowed into "no value" rather than thrown
 * across the FFI boundary; the engine then reports the secret as missing.
 */
class KeystoreVault(context: Context) : SecretVault {
    private val prefs = context.applicationContext
        .getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    override fun get(key: String): String? {
        val stored = prefs.getString(key, null) ?: return null
        return try {
            val blob = Base64.decode(stored, Base64.NO_WRAP)
            if (blob.size <= IV_BYTES) return null
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, secretKey(), GCMParameterSpec(TAG_BITS, blob, 0, IV_BYTES))
            cipher.updateAAD(key.toByteArray())
            String(cipher.doFinal(blob, IV_BYTES, blob.size - IV_BYTES), Charsets.UTF_8)
        } catch (e: Exception) {
            null
        }
    }

    // commit() on purpose: the engine must know the secret is on disk before it carries on.
    @SuppressLint("ApplySharedPref")
    override fun set(key: String, value: String) {
        try {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, secretKey())
            cipher.updateAAD(key.toByteArray())
            val data = cipher.doFinal(value.toByteArray(Charsets.UTF_8))
            val blob = cipher.iv + data
            prefs.edit().putString(key, Base64.encodeToString(blob, Base64.NO_WRAP)).commit()
        } catch (e: Exception) {
            // Nothing stored; the engine will find the secret missing and ask again.
        }
    }

    @SuppressLint("ApplySharedPref")
    override fun delete(key: String) {
        prefs.edit().remove(key).commit()
    }

    @Synchronized
    private fun secretKey(): SecretKey {
        val store = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(
                ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    private companion object {
        const val ANDROID_KEYSTORE = "AndroidKeyStore"
        const val ALIAS = "peeper.vault.v1"
        const val PREFS = "peeper_vault"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_BYTES = 12
        const val TAG_BITS = 128
    }
}
