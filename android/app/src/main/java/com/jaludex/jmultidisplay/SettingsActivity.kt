package com.jaludex.jmultidisplay

import android.content.Intent
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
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
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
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
private fun ConnectionColumn(
    host: String,
    portText: String,
    allowHevc: Boolean,
    keepScreenOn: Boolean,
    useTls: Boolean,
    pin: String,
    certFingerprint: String,
    pairingUri: String,
    onHostChange: (String) -> Unit,
    onPortChange: (String) -> Unit,
    onAllowHevcChange: (Boolean) -> Unit,
    onKeepScreenOnChange: (Boolean) -> Unit,
    onUseTlsChange: (Boolean) -> Unit,
    onPinChange: (String) -> Unit,
    onCertFingerprintChange: (String) -> Unit,
    onPairingUriChange: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(
            value = host,
            onValueChange = onHostChange,
            label = { Text(stringResource(R.string.settings_host)) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )

        OutlinedTextField(
            value = portText,
            onValueChange = onPortChange,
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
                text = stringResource(R.string.settings_tls),
                modifier = Modifier.weight(1f).padding(end = 12.dp),
            )
            Switch(checked = useTls, onCheckedChange = onUseTlsChange)
        }

        if (useTls) {
            OutlinedTextField(
                value = pin,
                onValueChange = onPinChange,
                label = { Text(stringResource(R.string.settings_pin)) },
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = certFingerprint,
                onValueChange = onCertFingerprintChange,
                label = { Text(stringResource(R.string.settings_fp)) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
        }

        OutlinedTextField(
            value = pairingUri,
            onValueChange = onPairingUriChange,
            label = { Text(stringResource(R.string.settings_uri)) },
            singleLine = true,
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
            Switch(checked = allowHevc, onCheckedChange = onAllowHevcChange)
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
            Switch(checked = keepScreenOn, onCheckedChange = onKeepScreenOnChange)
        }
    }
}

@Composable
private fun InfoAndGuideColumn(
    avcCaps: DecoderCaps?,
    hevcCaps: DecoderCaps?,
    noneText: String,
    discoveredHosts: List<DiscoveredHost>,
    onSelectHost: (DiscoveredHost) -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier.padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    text = stringResource(R.string.settings_wifi_hosts),
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                )
                if (discoveredHosts.isEmpty()) {
                    Text(
                        text = stringResource(R.string.settings_wifi_scanning),
                        style = MaterialTheme.typography.bodySmall,
                    )
                } else {
                    for (item in discoveredHosts) {
                        OutlinedButton(
                            onClick = { onSelectHost(item) },
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Text("${item.serviceName} (${item.host}:${item.port})")
                        }
                    }
                }
            }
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

        Card(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier.padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    text = stringResource(R.string.settings_usb_guide_title),
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    text = stringResource(R.string.settings_usb_guide_steps),
                    style = MaterialTheme.typography.bodySmall,
                )
                OutlinedButton(
                    onClick = {
                        val candidates = listOf(
                            Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS,
                            Settings.ACTION_DEVICE_INFO_SETTINGS,
                            Settings.ACTION_SETTINGS,
                        )
                        for (action in candidates) {
                            try {
                                context.startActivity(Intent(action))
                                break
                            } catch (_: Exception) {
                            }
                        }
                    },
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(stringResource(R.string.settings_open_dev_options))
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
    var useTls by remember { mutableStateOf(initial.useTls) }
    var pin by remember { mutableStateOf(initial.pin) }
    var certFingerprint by remember { mutableStateOf(initial.certFingerprint) }
    var pairingUri by remember { mutableStateOf("") }
    var discoveredHosts by remember { mutableStateOf<List<DiscoveredHost>>(emptyList()) }
    var errorMsg by remember { mutableStateOf<String?>(null) }
    val invalidMsg = stringResource(R.string.settings_invalid)
    val tlsInvalidMsg = stringResource(R.string.settings_tls_invalid)
    val noneText = stringResource(R.string.settings_none)
    val context = LocalContext.current

    DisposableEffect(context) {
        val discovery = WifiDiscovery(context) { updated -> discoveredHosts = updated }
        discovery.start()
        onDispose { discovery.stop() }
    }

    val onSelectDiscovered: (DiscoveredHost) -> Unit = { item ->
        host = item.host
        portText = item.port.toString()
        if (item.fingerprint.isNotEmpty()) {
            certFingerprint = item.fingerprint
        }
        useTls = true
        errorMsg = null
    }

    val onPairingChange: (String) -> Unit = { raw ->
        pairingUri = raw
        AppPrefs.parsePairingUri(raw)?.let { parsed ->
            host = parsed.host
            portText = parsed.port.toString()
            pin = parsed.pin
            certFingerprint = parsed.fingerprint
            useTls = true
            errorMsg = null
        }
    }

    BoxWithConstraints(modifier = Modifier.fillMaxSize()) {
        val wide = maxWidth >= 600.dp
        Column(
            modifier = Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(18.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                text = stringResource(R.string.settings_title),
                style = MaterialTheme.typography.headlineSmall,
                fontWeight = FontWeight.Bold,
            )

            if (wide) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(16.dp),
                    verticalAlignment = Alignment.Top,
                ) {
                    ConnectionColumn(
                        host = host,
                        portText = portText,
                        allowHevc = allowHevc,
                        keepScreenOn = keepScreenOn,
                        useTls = useTls,
                        pin = pin,
                        certFingerprint = certFingerprint,
                        pairingUri = pairingUri,
                        onHostChange = { host = it; errorMsg = null },
                        onPortChange = { portText = it.filter(Char::isDigit); errorMsg = null },
                        onAllowHevcChange = { allowHevc = it },
                        onKeepScreenOnChange = { keepScreenOn = it },
                        onUseTlsChange = { useTls = it; errorMsg = null },
                        onPinChange = { pin = it.filter(Char::isDigit); errorMsg = null },
                        onCertFingerprintChange = { certFingerprint = it; errorMsg = null },
                        onPairingUriChange = onPairingChange,
                        modifier = Modifier.weight(1f),
                    )
                    InfoAndGuideColumn(
                        avcCaps = avcCaps,
                        hevcCaps = hevcCaps,
                        noneText = noneText,
                        discoveredHosts = discoveredHosts,
                        onSelectHost = onSelectDiscovered,
                        modifier = Modifier.weight(1f),
                    )
                }
            } else {
                ConnectionColumn(
                    host = host,
                    portText = portText,
                    allowHevc = allowHevc,
                    keepScreenOn = keepScreenOn,
                    useTls = useTls,
                    pin = pin,
                    certFingerprint = certFingerprint,
                    pairingUri = pairingUri,
                    onHostChange = { host = it; errorMsg = null },
                    onPortChange = { portText = it.filter(Char::isDigit); errorMsg = null },
                    onAllowHevcChange = { allowHevc = it },
                    onKeepScreenOnChange = { keepScreenOn = it },
                    onUseTlsChange = { useTls = it; errorMsg = null },
                    onPinChange = { pin = it.filter(Char::isDigit); errorMsg = null },
                    onCertFingerprintChange = { certFingerprint = it; errorMsg = null },
                    onPairingUriChange = onPairingChange,
                    modifier = Modifier.fillMaxWidth(),
                )
                InfoAndGuideColumn(
                    avcCaps = avcCaps,
                    hevcCaps = hevcCaps,
                    noneText = noneText,
                    discoveredHosts = discoveredHosts,
                    onSelectHost = onSelectDiscovered,
                    modifier = Modifier.fillMaxWidth(),
                )
            }

            if (errorMsg != null) {
                Text(text = errorMsg!!, color = MaterialTheme.colorScheme.error)
            }

            Spacer(modifier = Modifier.height(2.dp))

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
                        val normFp = AppPrefs.normalizeFingerprint(certFingerprint)
                        val trimmedPin = pin.trim()
                        if (trimmedHost.isEmpty() || parsedPort == null || parsedPort !in 1..65535) {
                            errorMsg = invalidMsg
                        } else if (useTls && (trimmedPin.isEmpty() || !AppPrefs.isValidFingerprint(normFp))) {
                            errorMsg = tlsInvalidMsg
                        } else {
                            onSave(
                                AppSettings(
                                    host = trimmedHost,
                                    port = parsedPort,
                                    allowHevc = allowHevc,
                                    keepScreenOn = keepScreenOn,
                                    useTls = useTls,
                                    pin = trimmedPin,
                                    certFingerprint = normFp,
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
}
