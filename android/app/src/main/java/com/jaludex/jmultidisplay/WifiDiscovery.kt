package com.jaludex.jmultidisplay

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.Handler
import android.os.Looper
import android.util.Log
import java.util.concurrent.CopyOnWriteArrayList

data class DiscoveredHost(
    val serviceName: String,
    val host: String,
    val port: Int,
    val fingerprint: String,
)

class WifiDiscovery(
    context: Context,
    private val onHostsChanged: (List<DiscoveredHost>) -> Unit,
) {
    companion object {
        private const val TAG = "jmd-nsd"
        private const val SERVICE_TYPE = "_jmultidisplay._tcp."
    }

    private val nsd = context.getSystemService(Context.NSD_SERVICE) as? NsdManager
    private val wifiMgr = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
    private var multicastLock: WifiManager.MulticastLock? = null
    private val hosts = CopyOnWriteArrayList<DiscoveredHost>()
    private val mainHandler = Handler(Looper.getMainLooper())
    private var discoveryListener: NsdManager.DiscoveryListener? = null

    fun start() {
        val mgr = nsd ?: return
        if (discoveryListener != null) return
        runCatching {
            multicastLock = wifiMgr?.createMulticastLock("jmd-mdns")?.apply {
                setReferenceCounted(false)
                acquire()
            }
        }
        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(regType: String) {
                Log.i(TAG, "mDNS discovery started: $regType")
            }

            override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                if (!serviceInfo.serviceType.contains("_jmultidisplay")) return
                @Suppress("DEPRECATION")
                mgr.resolveService(
                    serviceInfo,
                    object : NsdManager.ResolveListener {
                        override fun onResolveFailed(info: NsdServiceInfo, errorCode: Int) {
                            Log.w(TAG, "Resolve failed ($errorCode): ${info.serviceName}")
                        }

                        override fun onServiceResolved(resolved: NsdServiceInfo) {
                            @Suppress("DEPRECATION")
                            val addr = resolved.host ?: return
                            val ip = addr.hostAddress
                            if (ip.isNullOrBlank()) return
                            val fpBytes = resolved.attributes["fp"]
                            val fp = fpBytes?.toString(Charsets.UTF_8)
                                ?.let(AppPrefs::normalizeFingerprint)
                                .orEmpty()
                            @Suppress("DEPRECATION")
                            val item = DiscoveredHost(
                                serviceName = resolved.serviceName,
                                host = ip,
                                port = resolved.port,
                                fingerprint = fp,
                            )
                            hosts.removeAll { it.host == item.host && it.port == item.port }
                            hosts.add(item)
                            val snapshot = hosts.toList()
                            mainHandler.post { onHostsChanged(snapshot) }
                        }
                    },
                )
            }

            override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                hosts.removeAll { it.serviceName == serviceInfo.serviceName }
                val snapshot = hosts.toList()
                mainHandler.post { onHostsChanged(snapshot) }
            }

            override fun onDiscoveryStopped(serviceType: String) = Unit
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                Log.w(TAG, "Start discovery failed: $errorCode")
            }

            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) = Unit
        }
        discoveryListener = listener
        runCatching {
            mgr.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, listener)
        }.onFailure {
            Log.w(TAG, "discoverServices failed: ${it.message}")
            discoveryListener = null
        }
    }

    fun stop() {
        val listener = discoveryListener
        discoveryListener = null
        if (listener != null) {
            runCatching { nsd?.stopServiceDiscovery(listener) }
        }
        runCatching { multicastLock?.release() }
        multicastLock = null
    }
}
