package app.clippond.keyboard.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.clippond.R

/** What the keyboard does with what is typed and copied. Setup says the same. */
@Composable
fun WhatStays() {
    Column(Modifier.padding(16.dp), Arrangement.spacedBy(8.dp)) {
        listOf(R.string.set_stays_typed, R.string.set_stays_copied, R.string.set_stays_private)
            .forEach { Text(stringResource(it)) }
    }
}
