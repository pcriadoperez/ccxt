package com.ccxt.phone

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** This phone's key and the computer it belongs to, encrypted with a key that cannot leave the phone's secure hardware. Never in a backup. */
class Saved(context: Context, name: String) {
    private val file = File(context.noBackupFilesDir, name)

    fun read(): ByteArray? = runCatching {
        val all = file.readBytes()
        Cipher.getInstance(KIND).run {
            init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, all, 0, 12))
            doFinal(all, 12, all.size - 12)
        }
    }.getOrNull()

    fun write(data: ByteArray?) {
        if (data == null) {
            file.delete()
            return
        }
        val cipher = Cipher.getInstance(KIND).apply { init(Cipher.ENCRYPT_MODE, key()) }
        file.writeBytes(cipher.iv + cipher.doFinal(data))
    }

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).setKeySize(256).build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run { init(spec); generateKey() }
    }

    private companion object {
        const val ALIAS = "remote"
        const val KIND = "AES/GCM/NoPadding"
    }
}
