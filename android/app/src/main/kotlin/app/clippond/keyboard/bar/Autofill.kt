package app.clippond.keyboard.bar

import android.annotation.SuppressLint
import android.content.Context
import android.content.res.ColorStateList
import android.graphics.drawable.Icon
import android.os.Bundle
import android.util.Size
import android.view.View
import android.view.inputmethod.InlineSuggestionsRequest
import android.view.inputmethod.InlineSuggestionsResponse
import android.widget.inline.InlinePresentationSpec
import androidx.autofill.inline.UiVersions
import androidx.autofill.inline.common.TextViewStyle
import androidx.autofill.inline.common.ViewStyle
import androidx.autofill.inline.v1.InlineSuggestionUi
import app.clippond.R
import app.clippond.keyboard.look.Colors

/**
 * Lets the phone's password manager put its suggestions into the bar. It draws them
 * itself, so the keyboard never sees what is in them.
 */
class Autofill(private val context: Context) {
    private val density = context.resources.displayMetrics.density
    /** Counts the answers, as the views of an old one may still come in. */
    private var turn = 0

    fun request(colors: Colors): InlineSuggestionsRequest {
        val spec = InlinePresentationSpec.Builder(size(60, 32), size(240, 36)).setStyle(style(colors.onBackground())).build()
        return InlineSuggestionsRequest.Builder(listOf(spec)).setMaxSuggestionCount(MOST).build()
    }

    fun show(response: InlineSuggestionsResponse, onViews: (List<View>) -> Unit) {
        val asked = ++turn
        val offered = response.inlineSuggestions.take(MOST)
        if (offered.isEmpty()) return onViews(emptyList())
        val views = arrayOfNulls<View>(offered.size)
        var missing = offered.size
        offered.forEachIndexed { i, suggestion ->
            suggestion.inflate(context, size(WRAP, 36), context.mainExecutor) { view ->
                views[i] = view
                if (--missing == 0 && asked == turn) onViews(views.filterNotNull())
            }
        }
    }

    fun forget() {
        turn++
    }

    // The library's own way to describe a style is marked as not for everybody.
    @SuppressLint("RestrictedApi")
    private fun style(colors: Colors): Bundle {
        val chip = Icon.createWithResource(context, R.drawable.autofill_chip)
            .setTintList(ColorStateList.valueOf(colors.key))
        val style = InlineSuggestionUi.newStyleBuilder()
            .setChipStyle(ViewStyle.Builder().setBackground(chip).setPadding(px(12), 0, px(12), 0).build())
            .setTitleStyle(TextViewStyle.Builder().setTextColor(colors.ink).setTextSize(14f).build())
            .setSubtitleStyle(TextViewStyle.Builder().setTextColor(colors.quiet).setTextSize(12f).build())
            .build()
        return UiVersions.newStylesBuilder().addStyle(style).build()
    }

    private fun size(width: Int, height: Int) = Size(if (width == WRAP) WRAP else px(width), px(height))
    private fun px(dp: Int) = (dp * density).toInt()

    private companion object {
        const val MOST = 6
        const val WRAP = android.view.ViewGroup.LayoutParams.WRAP_CONTENT
    }
}
