package com.jaludex.jmultidisplay

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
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
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp

class SettingsActivity : ComponentActivity() {
    companion object {
        const val EXTRA_SCREEN = "screen"
        const val SCREEN_GENERAL = "general"
        const val SCREEN_USB = "usb"
        const val SCREEN_WIRELESS = "wireless"
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val initial = AppPrefs.load(this)
        val screen = intent.getStringExtra(EXTRA_SCREEN) ?: SCREEN_GENERAL
        val saveAndClose: (AppSettings) -> Unit = { updated ->
            AppPrefs.save(this, updated)
            finish()
        }

        setContent {
            MaterialTheme(colorScheme = darkColorScheme()) {
                Surface(modifier = Modifier.fillMaxSize()) {
                    when (screen) {
                        SCREEN_USB -> UsbConnectionScreen(
                            onUseUsb = {
                                saveAndClose(
                                    initial.copy(
                                        host = AppPrefs.DEFAULT_HOST,
                                        port = AppPrefs.DEFAULT_PORT,
                                        useTls = false,
                                    ),
                                )
                            },
                            onBack = { finish() },
                        )
                        SCREEN_WIRELESS -> WirelessConnectionScreen(
                            initial = initial,
                            onSave = saveAndClose,
                            onCancel = { finish() },
                        )
                        else -> GeneralSettingsScreen(
                            initial = initial,
                            avcCaps = AppPrefs.queryHwDecoderCaps(AppPrefs.MIME_AVC, 2560),
                            hevcCaps = AppPrefs.queryHwDecoderCaps(AppPrefs.MIME_HEVC, 2560),
                            onSave = saveAndClose,
                            onCancel = { finish() },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun ToggleRow(label: String, checked: Boolean, onCheckedChange: (Boolean) -> Unit) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(
            text = label,
            modifier = Modifier.weight(1f).padding(end = 12.dp),
        )
        Switch(checked = checked, onCheckedChange = onCheckedChange)
    }
}

@Composable
private fun UsbConnectionScreen(onUseUsb: () -> Unit, onBack: () -> Unit) {
    val context = LocalContext.current
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(18.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            text = stringResource(R.string.usb_screen_title),
            style = MaterialTheme.typography.headlineSmall,
            fontWeight = FontWeight.Bold,
        )
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    text = stringResource(R.string.settings_usb_guide_title),
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    text = stringResource(R.string.settings_usb_guide_steps),
                    style = MaterialTheme.typography.bodyMedium,
                )
                Spacer(modifier = Modifier.height(4.dp))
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
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            OutlinedButton(onClick = onBack, modifier = Modifier.weight(1f)) {
                Text(stringResource(R.string.btn_back))
            }
            Button(onClick = onUseUsb, modifier = Modifier.weight(1f)) {
                Text(stringResource(R.string.usb_use_mode))
            }
        }
    }
}

@Composable
private fun WirelessFieldsColumn(
    selectedLabel: String?,
    host: String,
    portText: String,
    useTls: Boolean,
    pin: String,
    certFingerprint: String,
    pairingUri: String,
    showAdvanced: Boolean,
    onToggleAdvanced: () -> Unit,
    onHostChange: (String) -> Unit,
    onPortChange: (String) -> Unit,
    onUseTlsChange: (Boolean) -> Unit,
    onPinChange: (String) -> Unit,
    onCertFingerprintChange: (String) -> Unit,
    onPairingUriChange: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(
            text = if (selectedLabel != null) {
                stringResource(R.string.wifi_selected_pc, selectedLabel)
            } else {
                stringResource(R.string.wifi_select_pc_hint)
            },
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = if (selectedLabel != null) FontWeight.SemiBold else FontWeight.Normal,
        )

        OutlinedTextField(
            value = pin,
            onValueChange = onPinChange,
            label = { Text(stringResource(R.string.settings_pin)) },
            singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            modifier = Modifier.fillMaxWidth(),
        )

        OutlinedButton(onClick = onToggleAdvanced, modifier = Modifier.fillMaxWidth()) {
            Text(
                stringResource(
                    if (showAdvanced) R.string.wifi_advanced_hide else R.string.wifi_advanced_show,
                ),
            )
        }

        if (showAdvanced) {
            OutlinedTextField(
                value = pairingUri,
                onValueChange = onPairingUriChange,
                label = { Text(stringResource(R.string.settings_uri)) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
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
            ToggleRow(stringResource(R.string.settings_tls), useTls, onUseTlsChange)
            OutlinedTextField(
                value = certFingerprint,
                onValueChange = onCertFingerprintChange,
                label = { Text(stringResource(R.string.settings_fp)) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
        }
    }
}

@Composable
private fun WirelessDiscoveryCard(
    discoveredHosts: List<DiscoveredHost>,
    onSelectHost: (DiscoveredHost) -> Unit,
    modifier: Modifier = Modifier,
) {
    Card(modifier = modifier) {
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
}

@Composable
private fun WirelessConnectionScreen(
    initial: AppSettings,
    onSave: (AppSettings) -> Unit,
    onCancel: () -> Unit,
) {
    var host by remember { mutableStateOf(initial.host) }
    var portText by remember { mutableStateOf(initial.port.toString()) }
    var useTls by remember { mutableStateOf(initial.useTls) }
    var pin by remember { mutableStateOf(initial.pin) }
    var certFingerprint by remember { mutableStateOf(initial.certFingerprint) }
    var pairingUri by remember { mutableStateOf("") }
    var selectedLabel by remember {
        mutableStateOf(
            if (initial.useTls && initial.host != AppPrefs.DEFAULT_HOST) {
                "${initial.host}:${initial.port}"
            } else {
                null
            },
        )
    }
    var showAdvanced by remember { mutableStateOf(false) }
    var discoveredHosts by remember { mutableStateOf<List<DiscoveredHost>>(emptyList()) }
    var errorMsg by remember { mutableStateOf<String?>(null) }
    val invalidMsg = stringResource(R.string.settings_invalid)
    val tlsInvalidMsg = stringResource(R.string.settings_tls_invalid)
    val selectPcHintMsg = stringResource(R.string.wifi_select_pc_hint)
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
        val fpHint = if (item.fingerprint.length >= 12) " · fp:${item.fingerprint.take(12)}…" else ""
        selectedLabel = "${item.serviceName} (${item.host}:${item.port}$fpHint)"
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
            selectedLabel = "${parsed.host}:${parsed.port}"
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
                text = stringResource(R.string.wifi_screen_title),
                style = MaterialTheme.typography.headlineSmall,
                fontWeight = FontWeight.Bold,
            )

            if (wide) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(16.dp),
                    verticalAlignment = Alignment.Top,
                ) {
                    WirelessFieldsColumn(
                        selectedLabel = selectedLabel,
                        host = host,
                        portText = portText,
                        useTls = useTls,
                        pin = pin,
                        certFingerprint = certFingerprint,
                        pairingUri = pairingUri,
                        showAdvanced = showAdvanced,
                        onToggleAdvanced = { showAdvanced = !showAdvanced },
                        onHostChange = { host = it; selectedLabel = null; errorMsg = null },
                        onPortChange = { portText = it.filter(Char::isDigit); errorMsg = null },
                        onUseTlsChange = { useTls = it; errorMsg = null },
                        onPinChange = { pin = it.filter(Char::isDigit); errorMsg = null },
                        onCertFingerprintChange = { certFingerprint = it; errorMsg = null },
                        onPairingUriChange = onPairingChange,
                        modifier = Modifier.weight(1f),
                    )
                    WirelessDiscoveryCard(
                        discoveredHosts = discoveredHosts,
                        onSelectHost = onSelectDiscovered,
                        modifier = Modifier.weight(1f),
                    )
                }
            } else {
                WirelessDiscoveryCard(
                    discoveredHosts = discoveredHosts,
                    onSelectHost = onSelectDiscovered,
                    modifier = Modifier.fillMaxWidth(),
                )
                WirelessFieldsColumn(
                    selectedLabel = selectedLabel,
                    host = host,
                    portText = portText,
                    useTls = useTls,
                    pin = pin,
                    certFingerprint = certFingerprint,
                    pairingUri = pairingUri,
                    showAdvanced = showAdvanced,
                    onToggleAdvanced = { showAdvanced = !showAdvanced },
                    onHostChange = { host = it; selectedLabel = null; errorMsg = null },
                    onPortChange = { portText = it.filter(Char::isDigit); errorMsg = null },
                    onUseTlsChange = { useTls = it; errorMsg = null },
                    onPinChange = { pin = it.filter(Char::isDigit); errorMsg = null },
                    onCertFingerprintChange = { certFingerprint = it; errorMsg = null },
                    onPairingUriChange = onPairingChange,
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
                        if (!useTls && trimmedHost == AppPrefs.DEFAULT_HOST) {
                            errorMsg = selectPcHintMsg
                        } else if (trimmedHost.isEmpty() || parsedPort == null || parsedPort !in 1..65535) {
                            errorMsg = invalidMsg
                        } else if (useTls && (trimmedPin.isEmpty() || !AppPrefs.isValidFingerprint(normFp))) {
                            errorMsg = tlsInvalidMsg
                        } else {
                            onSave(
                                initial.copy(
                                    host = trimmedHost,
                                    port = parsedPort,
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

@Composable
private fun GeneralSettingsScreen(
    initial: AppSettings,
    avcCaps: DecoderCaps?,
    hevcCaps: DecoderCaps?,
    onSave: (AppSettings) -> Unit,
    onCancel: () -> Unit,
) {
    var allowHevc by remember { mutableStateOf(initial.allowHevc) }
    var keepScreenOn by remember { mutableStateOf(initial.keepScreenOn) }
    val noneText = stringResource(R.string.settings_none)
    val context = LocalContext.current
    val appVersion = remember(context) {
        try {
            context.packageManager.getPackageInfo(context.packageName, 0).versionName ?: "0.1.0"
        } catch (_: Exception) {
            "0.1.0"
        }
    }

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
        ToggleRow(stringResource(R.string.settings_hevc), allowHevc) { allowHevc = it }
        ToggleRow(stringResource(R.string.settings_keep_on), keepScreenOn) { keepScreenOn = it }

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
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    text = stringResource(R.string.about_title),
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                )
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Image(
                        painter = painterResource(R.drawable.ic_logo),
                        contentDescription = stringResource(R.string.app_name),
                        modifier = Modifier.size(44.dp),
                    )
                    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(
                            text = "${stringResource(R.string.app_name)} v$appVersion",
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.Bold,
                        )
                        Text(
                            text = stringResource(R.string.about_author),
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
                Text(
                    text = stringResource(R.string.about_description),
                    style = MaterialTheme.typography.bodySmall,
                )
                Text(
                    text = stringResource(R.string.about_license),
                    style = MaterialTheme.typography.bodySmall,
                )
                Text(
                    text = "${stringResource(R.string.about_credits_title)}: ${stringResource(R.string.about_credits_body)}",
                    style = MaterialTheme.typography.bodySmall,
                )
                OutlinedButton(
                    onClick = {
                        try {
                            context.startActivity(
                                Intent(
                                    Intent.ACTION_VIEW,
                                    Uri.parse("https://github.com/Jaludex/jmultidisplay"),
                                ),
                            )
                        } catch (_: Exception) {
                        }
                    },
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(stringResource(R.string.about_repo_label))
                }
            }
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            OutlinedButton(onClick = onCancel, modifier = Modifier.weight(1f)) {
                Text(stringResource(R.string.settings_cancel))
            }
            Button(
                onClick = {
                    onSave(
                        initial.copy(
                            allowHevc = allowHevc,
                            keepScreenOn = keepScreenOn,
                        ),
                    )
                },
                modifier = Modifier.weight(1f),
            ) {
                Text(stringResource(R.string.settings_save))
            }
        }
    }
}
