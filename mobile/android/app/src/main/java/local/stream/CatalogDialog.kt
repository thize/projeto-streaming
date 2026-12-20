package local.stream

import android.app.Activity
import android.app.AlertDialog
import android.os.Handler
import android.os.Looper
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

internal class CatalogDialog(
    private val activity: Activity,
    private val entry: Button,
    private val send: (Int, Boolean) -> Boolean
) {
    private val catalog = AppCatalog()
    private val timer = Handler(Looper.getMainLooper())
    private var dialog: AlertDialog? = null
    private var confirmation: AlertDialog? = null
    private var rows: LinearLayout? = null
    private var notice: TextView? = null
    private val gap = (12 * activity.resources.displayMetrics.density).toInt()

    fun receive(text: String) {
        val previous = catalog.names
        val previousOwned = catalog.owned
        catalog.receive(text)
        if (previous != catalog.names || previousOwned != catalog.owned) confirmation?.dismiss()
        entry.visibility = if (catalog.names.isEmpty()) View.GONE else View.VISIBLE
        if (catalog.names.isEmpty()) dialog?.dismiss()
        render()
    }

    fun show() {
        if (dialog != null || catalog.names.isEmpty()) return
        val content = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(gap, gap, gap, 0)
        }
        notice = TextView(activity).also { content.addView(it) }
        val items = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
        rows = items
        content.addView(ScrollView(activity).apply { addView(items) }, LinearLayout.LayoutParams(-1, 0, 1f))
        dialog = AlertDialog.Builder(activity)
            .setTitle("Aplicativos do Mac")
            .setView(content)
            .setNegativeButton("Voltar", null)
            .setOnDismissListener {
                confirmation?.dismiss()
                dialog = null
                notice = null
                rows = null
            }.show()
        render()
    }

    private fun render() {
        val pending = catalog.pending
        entry.text = when {
            pending != null -> "Aguardando o Mac"
            dialog == null && catalog.message.isNotEmpty() -> "Aplicativos · resposta"
            else -> "Aplicativos"
        }
        val items = rows ?: return
        notice?.text = catalog.message.ifEmpty {
            if (catalog.modern) "O Mac precisa aprovar os pedidos."
            else "Este Mac não informa o estado dos aplicativos."
        }
        items.removeAllViews()
        for ((index, name) in catalog.names.withIndex()) {
            val active = index in catalog.running
            items.addView(TextView(activity).apply {
                text = if (active) "$name · Em execução" else name
                textSize = 17f
                setPadding(0, gap, 0, 0)
            })
            val actions = LinearLayout(activity)
            fun option(title: String, action: () -> Unit) {
                actions.addView(Button(activity).apply {
                    text = title
                    contentDescription = "$title $name"
                    isAllCaps = false
                    isEnabled = pending == null
                    setOnClickListener { action() }
                }, LinearLayout.LayoutParams(0, -2, 1f))
            }
            option(if (active) "Retomar" else "Abrir") { request(index, false) }
            if (index in catalog.owned) option("Fechar") {
                val snapshot = catalog.names
                confirmation = AlertDialog.Builder(activity)
                    .setTitle("Fechar $name?")
                    .setMessage("Salve seu progresso antes de continuar. Alterações não salvas podem ser perdidas. O Mac precisa aprovar o fechamento.")
                    .setPositiveButton("Pedir fechamento") { _, _ ->
                        if (snapshot === catalog.names && dialog?.isShowing == true) request(index, true)
                    }
                    .setNegativeButton("Cancelar", null)
                    .setOnDismissListener { confirmation = null }
                    .show()
            }
            items.addView(actions)
        }
    }

    private fun request(index: Int, close: Boolean) {
        val pending = catalog.request(index, close) { send(index, close) }
        if (pending != null) {
            timer.postDelayed({
                if (catalog.pending === pending) {
                    catalog.timeout(pending)
                    render()
                }
            }, 45_000)
        }
        render()
    }

    fun dispose() {
        timer.removeCallbacksAndMessages(null)
        confirmation?.dismiss()
        dialog?.dismiss()
        entry.visibility = View.GONE
    }
}
