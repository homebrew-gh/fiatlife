package com.fiatlife.app.ui.components

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.SystemClock
import android.provider.OpenableColumns
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.FileProvider
import com.fiatlife.app.data.security.BackSoon
import com.fiatlife.app.data.server.fileType
import java.io.File
import java.io.IOException

/** Asks for a file; [onFile] gets its bytes, type and name. Call the result to open the picker. */
@Composable
fun rememberFilePicker(onFile: (ByteArray, String, String) -> Unit): () -> Unit {
    val context = LocalContext.current
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri: Uri? ->
        if (uri == null) return@rememberLauncherForActivityResult
        val files = context.contentResolver
        try {
            val bytes = files.openInputStream(uri)?.use { it.readBytes() } ?: throw IOException("no content")
            val name = files.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
            onFile(bytes, files.getType(uri) ?: "application/octet-stream", name?.takeIf { it.isNotBlank() } ?: "Attachment")
        } catch (e: IOException) {
            Toast.makeText(context, "That file couldn't be read.", Toast.LENGTH_LONG).show()
        }
    }
    return { BackSoon.expect(SystemClock.elapsedRealtime()); launcher.launch("*/*") }
}

/** Shows a file in whatever app on the phone opens its kind. */
fun openFile(context: Context, bytes: ByteArray) {
    val (mime, ext) = fileType(bytes)
    // One copy at a time: the lasting ones are in the app's private folder.
    val dir = File(context.cacheDir, "open").apply { deleteRecursively(); mkdirs() }
    val file = File(dir, "attachment.$ext").apply { writeBytes(bytes) }
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
    try {
        context.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, mime).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
    } catch (e: ActivityNotFoundException) {
        Toast.makeText(context, "No app on this phone opens this kind of file.", Toast.LENGTH_LONG).show()
    }
}

/** Why a file couldn't be fetched. */
fun sayFileMissing(context: Context) = Toast.makeText(context, "That file isn't on this phone, and your server didn't send it.", Toast.LENGTH_LONG).show()
