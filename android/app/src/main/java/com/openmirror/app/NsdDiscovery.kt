package com.openmirror.app

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import com.openmirror.protocol.Endpoint

const val OPENMIRROR_SERVICE_TYPE: String = "_openmirror._tcp.local."

interface HostDiscovery {
    fun start(onEndpoint: (Endpoint) -> Unit)
    fun stop()
}

class NsdDiscovery(context: Context) : HostDiscovery {
    private val appContext = context.applicationContext
    private val nsd = appContext.getSystemService(Context.NSD_SERVICE) as NsdManager
    private val lock = Any()
    private val pending = ArrayDeque<NsdServiceInfo>()
    private val seen = HashSet<Endpoint>()
    private var resolving = false
    private var started = false
    private var callback: ((Endpoint) -> Unit)? = null
    private var multicastLock: WifiManager.MulticastLock? = null

    private val discoveryListener = object : NsdManager.DiscoveryListener {
        override fun onDiscoveryStarted(regType: String) = Unit

        override fun onServiceFound(serviceInfo: NsdServiceInfo) {
            // Accept the service regardless of whether the platform reports the type with or
            // without the ".local." suffix; discovery was requested for _openmirror._tcp only.
            synchronized(lock) { pending.addLast(serviceInfo) }
            resolveNext()
        }

        override fun onServiceLost(serviceInfo: NsdServiceInfo) = Unit

        override fun onDiscoveryStopped(serviceType: String) = Unit

        override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
            stop()
        }

        override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) = Unit
    }

    private val resolveListener = object : NsdManager.ResolveListener {
        override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
            synchronized(lock) { resolving = false }
            resolveNext()
        }

        @Suppress("DEPRECATION")
        override fun onServiceResolved(serviceInfo: NsdServiceInfo) {
            synchronized(lock) { resolving = false }
            val txtAddress = serviceInfo.attributes["address"]?.toString(Charsets.UTF_8)
            val address = txtAddress?.takeIf { it.isNotBlank() } ?: serviceInfo.host?.hostAddress
            val port = serviceInfo.port
            if (!address.isNullOrBlank() && port in 1..0xFFFF) {
                val endpoint = Endpoint(address, port)
                val fresh = synchronized(lock) { seen.add(endpoint) }
                if (fresh) callback?.invoke(endpoint)
            }
            resolveNext()
        }
    }

    override fun start(onEndpoint: (Endpoint) -> Unit) {
        synchronized(lock) {
            if (started) return
            started = true
            callback = onEndpoint
            seen.clear()
            pending.clear()
            resolving = false
        }
        acquireMulticastLock()
        try {
            nsd.discoverServices(OPENMIRROR_SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, discoveryListener)
        } catch (_: Exception) {
            stop()
        }
    }

    override fun stop() {
        val wasStarted = synchronized(lock) {
            val active = started
            started = false
            callback = null
            pending.clear()
            resolving = false
            active
        }
        if (wasStarted) runCatching { nsd.stopServiceDiscovery(discoveryListener) }
        releaseMulticastLock()
    }

    private fun resolveNext() {
        val next = synchronized(lock) {
            if (!started || resolving || pending.isEmpty()) return
            resolving = true
            pending.removeFirst()
        }
        @Suppress("DEPRECATION")
        try {
            nsd.resolveService(next, resolveListener)
        } catch (_: Exception) {
            synchronized(lock) { resolving = false }
            resolveNext()
        }
    }

    private fun acquireMulticastLock() {
        val wifi = appContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager ?: return
        runCatching {
            val lock = wifi.createMulticastLock("openmirror-nsd")
            lock.setReferenceCounted(false)
            lock.acquire()
            multicastLock = lock
        }
    }

    private fun releaseMulticastLock() {
        runCatching { multicastLock?.release() }
        multicastLock = null
    }
}
