package app.clippond.keyboard.bar

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import app.clippond.R
import app.clippond.keyboard.settings.Tool

@get:DrawableRes
val Tool.icon
    get() = when (this) {
        Tool.CLIPS -> R.drawable.ic_tool_clips
        Tool.EMOJI -> R.drawable.ic_key_emoji
        Tool.STICKERS -> R.drawable.ic_tool_stickers
        Tool.EDIT -> R.drawable.ic_tool_edit
        Tool.NUMBERS -> R.drawable.ic_tool_numbers
        Tool.VOICE -> R.drawable.ic_tool_voice
        Tool.ONE_HAND -> R.drawable.ic_tool_one_hand
        Tool.FLOAT -> R.drawable.ic_tool_float
        Tool.UNDO -> R.drawable.ic_tool_undo
        Tool.REDO -> R.drawable.ic_tool_redo
        Tool.SELECT_ALL -> R.drawable.ic_tool_select_all
        Tool.COPY -> R.drawable.ic_tool_copy
        Tool.PASTE -> R.drawable.ic_tool_paste
        Tool.PRIVATE -> R.drawable.ic_tool_private
        Tool.LANGUAGE -> R.drawable.ic_key_language
        Tool.SETTINGS -> R.drawable.ic_tool_settings
    }

@get:StringRes
val Tool.label
    get() = when (this) {
        Tool.CLIPS -> R.string.tool_clips
        Tool.EMOJI -> R.string.tool_emoji
        Tool.STICKERS -> R.string.tool_stickers
        Tool.EDIT -> R.string.tool_edit
        Tool.NUMBERS -> R.string.tool_numbers
        Tool.VOICE -> R.string.tool_voice
        Tool.ONE_HAND -> R.string.tool_one_hand
        Tool.FLOAT -> R.string.tool_float
        Tool.UNDO -> R.string.edit_undo
        Tool.REDO -> R.string.edit_redo
        Tool.SELECT_ALL -> R.string.edit_select_all
        Tool.COPY -> R.string.edit_copy
        Tool.PASTE -> R.string.edit_paste
        Tool.PRIVATE -> R.string.tool_private
        Tool.LANGUAGE -> R.string.key_language
        Tool.SETTINGS -> R.string.tool_settings
    }
