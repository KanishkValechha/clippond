package app.clippond.probe

import android.app.PendingIntent
import android.app.assist.AssistStructure.ViewNode
import android.app.slice.Slice
import android.content.Intent
import android.os.CancellationSignal
import android.service.autofill.AutofillService
import android.service.autofill.Dataset
import android.service.autofill.Field
import android.service.autofill.FillCallback
import android.service.autofill.FillRequest
import android.service.autofill.FillResponse
import android.service.autofill.InlinePresentation
import android.service.autofill.Presentations
import android.service.autofill.SaveCallback
import android.service.autofill.SaveRequest
import android.view.autofill.AutofillId
import android.view.autofill.AutofillValue
import android.widget.inline.InlinePresentationSpec
import androidx.autofill.inline.v1.InlineSuggestionUi

/** Offers one made-up password for every field that asks for something, inside the keyboard. */
class PasswordManager : AutofillService() {
    override fun onFillRequest(request: FillRequest, cancel: CancellationSignal, callback: FillCallback) {
        val structure = request.fillContexts.last().structure
        val field = (0 until structure.windowNodeCount).firstNotNullOfOrNull { find(structure.getWindowNodeAt(it).rootViewNode) }
        val spec = request.inlineSuggestionsRequest?.inlinePresentationSpecs?.firstOrNull()
        if (field == null || spec == null) return callback.onSuccess(null)
        val shown = Presentations.Builder().setInlinePresentation(InlinePresentation(slice(spec), spec, false)).build()
        val filled = Field.Builder().setValue(AutofillValue.forText("made-up password")).setPresentations(shown).build()
        callback.onSuccess(FillResponse.Builder().addDataset(Dataset.Builder().setField(field, filled).build()).build())
    }

    private fun find(node: ViewNode): AutofillId? =
        if (node.autofillHints != null) node.autofillId
        else (0 until node.childCount).firstNotNullOfOrNull { find(node.getChildAt(it)) }

    // The library marks what every password manager has to call as not for everybody.
    @android.annotation.SuppressLint("RestrictedApi")
    private fun slice(spec: InlinePresentationSpec): Slice {
        val more = PendingIntent.getActivity(this, 0, Intent(this, FieldActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        check(spec.style.size() > 0)
        return InlineSuggestionUi.newContentBuilder(more).setTitle("Test login").build().slice
    }

    override fun onSaveRequest(request: SaveRequest, callback: SaveCallback) = callback.onSuccess()
}
