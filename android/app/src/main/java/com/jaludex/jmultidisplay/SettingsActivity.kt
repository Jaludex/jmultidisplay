package com.jaludex.jmultidisplay

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp

class SettingsActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val initial = AppPrefs.load(this)
        val avcCaps = AppPrefs.queryHwDecoderCaps(AppPrefs.MIME_AVC, 2560)
        val hevcCaps = AppPrefs.queryHwDecoderCaps(AppPrefs.MIME_HEVC, 2560)

        setContent {
            MaterialTheme(colorScheme = darkColorScheme()) {
                Surface(modifier = Modifier.fillMaxSize()) {
                    SettingsScreen(
                        initial = initial,
                        avcCaps = avcCaps,
                        hevcCaps = hevcCaps,
                        onSave = { updated ->
                            AppPrefs.save(this, updated)
                            finish()
                        },
                        onCancel = { finish() },
                    )
                }
            }
        }
    }
}

@Composable
private fun SettingsScreen(
    initial: AppSettings,
    avcCaps: DecoderCaps?,
    hevcCaps: DecoderCaps?,
    onSave: (AppSettings) -> Unit,
    onCancel: () -> Unit,
) {
    var host by remember { mutableStateOf(initial.host) }
    var portText by remember { mutableStateOf(initial.port.toString()) }
    var allowHevc by remember { mutableStateOf(initial.allowHevc) }
    var keepScreenOn by remember { mutableStateOf(initial.keepScreenOn) }
    var errorMsg by remember { mutableStateOf<String?>(null) }
    val invalidMsg = stringResource(R.string.settings_invalid)
    val noneText = stringResource(R.string.settings_none)

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            text = stringResource(R.string.settings_title),
            style = MaterialTheme.typography.headlineSmall,
            fontWeight = FontWeight.Bold,
        )

        OutlinedTextField(
            value = host,
            onValueChange = { host = it; errorMsg = null },
            label = { Text(stringResource(R.string.settings_host)) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )

        OutlinedTextField(
            value = portText,
            onValueChange = { portText = it.filter(Char::isDigit); errorMsg = null },
            label = { Text(stringResource(R.string.settings_port)) },
            singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            modifier = Modifier.fillMaxWidth(),
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = stringResource(R.string.settings_hevc),
                modifier = Modifier.weight(1f).padding(end = 12.dp),
            )
            Switch(checked = allowHevc, onCheckedChange = { allowHevc = it })
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = stringResource(R.string.settings_keep_on),
                modifier = Modifier.weight(1f).padding(end = 12.dp),
            )
            Switch(checked = keepScreenOn, onCheckedChange = { keepScreenOn = it })
        }

        Card(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier.padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Text(
                    text = stringResource(R.string.settings_decoders),
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    text = "H.264 (AVC): " + (avcCaps?.let { "${it.codecName} (${it.maxWidth}x${it.maxHeight})" } ?: noneText),
                    style = MaterialTheme.typography.bodySmall,
                )
                Text(
                    text = "H.265 (HEVC): " + (hevcCaps?.let { "${it.codecName} (${it.maxWidth}x${it.maxHeight})" } ?: noneText),
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }

        if (errorMsg != null) {
            Text(text = errorMsg!!, color = MaterialTheme.colorScheme.error)
        }

        Spacer(modifier = Modifier.height(4.dp))

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            OutlinedButton(onClick = onCancel, modifier = Modifier.weight(1f)) {
                Text(stringResource(R.string.settings_cancel))
            }
            Button(
                onClick = {
                    val trimmedHost = host.trim()
                    val parsedPort = portText.toIntOrNull()
                    if (trimmedHost.isEmpty() || parsedPort == null || parsedPort !in 1..65535) {
                        errorMsg = invalidMsg
                    } else {
                        onSave(
                            AppSettings(
                                host = trimmedHost,
                                port = parsedPort,
                                allowHevc = allowHevc,
                                keepScreenOn = keepScreenOn,
                            ),
                        )
                    }
                },
                modifier = Modifier.weight(1f),
            ) {
                Text(stringResource(R.string.settings_save))
            }
        }
    }
}
