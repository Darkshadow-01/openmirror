package com.openmirror.protocol

data class Endpoint(
    val address: String,
    val port: Int,
)

data class TrustedPeer(
    val publicKey: PublicKey,
    val name: String,
    val endpoint: Endpoint?,
    val pairedAt: Long,
)

interface TrustStore {
    fun add(peer: TrustedPeer)
    fun get(publicKey: PublicKey): TrustedPeer?
    fun list(): List<TrustedPeer>
    fun remove(publicKey: PublicKey): Boolean

    fun contains(publicKey: PublicKey): Boolean = get(publicKey) != null
    fun forget(publicKey: PublicKey): Boolean = remove(publicKey)
}

class InMemoryTrustStore : TrustStore {
    private val peers = HashMap<PublicKey, TrustedPeer>()

    override fun add(peer: TrustedPeer) {
        peers[peer.publicKey] = peer
    }

    override fun get(publicKey: PublicKey): TrustedPeer? = peers[publicKey]

    override fun list(): List<TrustedPeer> =
        peers.values.sortedWith { a, b -> compareUnsigned(a.publicKey.bytes, b.publicKey.bytes) }

    override fun remove(publicKey: PublicKey): Boolean = peers.remove(publicKey) != null
}
