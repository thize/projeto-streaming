package local.stream

import android.app.Activity
import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipboardManager
import android.os.PersistableBundle
import android.text.InputType
import android.view.View
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.widget.*
import androidx.core.widget.doAfterTextChanged

internal class TextReviewDialog(
    private val activity: Activity,
    private val worker: Worker,
    private val isCurrent: () -> Boolean,
    private val refresh: () -> Unit
) {
    private val exchange = worker.textExchange
    private var sheet: AlertDialog? = null
    private var clear: (() -> Unit)? = null
    private var update: (() -> Unit)? = null

    fun close() {
        val old = sheet
        sheet = null
        update = null
        clear?.invoke()
        clear = null
        old?.dismiss()
    }

    fun changed() { update?.invoke() }

    fun show() {
        if (sheet != null || !isCurrent()) return
        var review = exchange.open() ?: return
        val gap = (16 * activity.resources.displayMetrics.density).toInt()
        val content = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(gap, gap, gap, gap)
        }
        fun label(value: String) = TextView(activity).apply {
            text = value
            setPadding(0, gap/2, 0, gap/2)
            content.addView(this)
        }
        fun action(title: String, click: () -> Unit) = Button(activity).apply {
            text = title
            isAllCaps = false
            setOnClickListener {
                if (sheet?.isShowing == true && isCurrent() && exchange.available()) click()
            }
            content.addView(this)
        }
        val draft = EditText(activity).apply {
            setHint(R.string.text_draft)
            minLines = 2
            maxLines = 5
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or
                InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            imeOptions = imeOptions or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
            isSaveEnabled = false
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
            content.addView(this)
        }
        val count = label("")
        label("O envio pode substituir o texto copiado no computador. Ao fechar, o rascunho será descartado.")
        val send = action("Enviar ao computador") {
            if (worker.sendText(review,draft.text.toString())) close()
            else Toast.makeText(activity,"Não foi possível enviar. Confira a conexão.",Toast.LENGTH_SHORT).show()
        }
        fun validate() {
            val size = TextExchange.encode(draft.text.toString())?.size
            send.isEnabled = size != null
            count.text = when {
                draft.text.isEmpty() -> "0 de 16.384 bytes"
                size == null -> "Use texto UTF-8 válido, sem caractere nulo e com até 16.384 bytes."
                else -> "$size de 16.384 bytes"
            }
        }
        draft.doAfterTextChanged { validate() }
        validate()

        val notice = label("").apply { accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE }
        val received = label("").apply { isSaveEnabled = false }
        val reread = action("Revisar novo texto") {
            exchange.open()?.let { review = it }
            changed()
        }
        fun consume(copy: Boolean) {
            val value = exchange.preview(review)
            if (value != null && copy) {
                val clip = ClipData.newPlainText("Stream",value)
                clip.description.extras = PersistableBundle().apply {
                    putBoolean("android.content.extra.IS_SENSITIVE",true)
                }
                try {
                    activity.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
                } catch (_: SecurityException) {
                    Toast.makeText(activity,"O Android recusou a cópia.",Toast.LENGTH_SHORT).show()
                    return
                }
            }
            // A new arrival during the system call must remain unread.
            if (value != null) exchange.take(review)
            refresh()
        }
        val copy = action("Copiar para este aparelho") { consume(true) }
        val discard = action("Descartar recebido") { consume(false) }
        action("Desativar troca neste aparelho até reconectar") {
            exchange.revoke()
            close()
            refresh()
        }

        update = {
            val value = exchange.preview(review)
            val stale = exchange.changed(review)
            notice.text = when {
                stale -> "Chegou outro texto. Revise antes de copiar."
                value != null -> "Recebido do computador"
                else -> ""
            }
            received.text = value.orEmpty()
            val visible = if (value == null) View.GONE else View.VISIBLE
            received.visibility = visible
            copy.visibility = visible
            discard.visibility = visible
            reread.visibility = if (stale) View.VISIBLE else View.GONE
        }
        clear = {
            exchange.dismiss(review)
            draft.text.clear()
            received.text = null
        }
        val dialog = AlertDialog.Builder(activity).setTitle("Trocar texto")
            .setView(ScrollView(activity).apply { addView(content) })
            .setNegativeButton("Fechar",null).create()
        sheet = dialog
        dialog.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        dialog.setOnDismissListener { if (sheet === dialog) close() }
        changed()
        dialog.show()
    }
}
