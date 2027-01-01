package id.miwar.login

import android.content.Context
import android.graphics.BitmapFactory
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject

data class ClientAccount(
    val label: String,
    val xiaomiUserId: String?,
    val lastStatus: String?,
    val lastMessage: String?,
    val warDate: String? = null,
)

data class CreditPackageUi(
    val id: Long,
    val name: String,
    val credits: Long,
    val priceIdr: Long,
)

data class PendingInvoiceUi(
    val invoiceId: Long,
    val packageId: Long,
    val packageName: String,
    val credits: Long,
    val amountIdr: Long,
    val creditsBefore: Long,
    val qrPayload: String? = null,
    val qrKind: String = "dynamic",
    val expiresAtMs: Long? = null,
)

data class PendingInvoiceServerUi(
    val invoiceId: Long,
    val packageId: Long,
    val packageName: String,
    val credits: Long,
    val amountIdr: Long,
    val expiresAtMs: Long?,
    val orderId: String?,
)

data class LoginUiState(
    val username: String = "",
    val password: String = "",
    val restored: Boolean = false,
    val authToken: String = "",
    val email: String = "",
    val authEmail: String = "",
    val authPassword: String = "",
    val registerMode: Boolean = false,
    val credits: Long = 0,
    val packages: List<CreditPackageUi> = emptyList(),
    val packagesLoading: Boolean = false,
    val buyingPackageId: Long? = null,
    val pendingInvoice: PendingInvoiceUi? = null,
    val pendingInvoices: List<PendingInvoiceServerUi> = emptyList(),
    val pendingInvoicesLoading: Boolean = false,
    val watchingPayment: Boolean = false,
    val accounts: List<ClientAccount> = emptyList(),
    val dashboardLoaded: Boolean = false,
    val dashboardLoading: Boolean = false,
    val loading: Boolean = false,
    val status: String? = null,
    val error: String? = null,
    val sessions: List<StoredMiSession> = emptyList(),
    val addingSession: Boolean = false,
    val sendingUserId: String? = null,
    val maxAccounts: Int = 3,
    val captcha: ImageBitmap? = null,
    val captchaError: Boolean = false,
    val captchaPurpose: CaptchaPurpose? = null,
    val verifyOptions: List<Int>? = null,
    val addressType: String? = null,
    val codeSent: Boolean = false,
    val remaining: Int? = null,
    val sendingCode: Boolean = false,
    val codeGeneration: Int = 0,
)

/** State machine login Mi + pengiriman sesi ke bot. */
class LoginController(private val scope: CoroutineScope) {
    var state by mutableStateOf(LoginUiState())
        private set

    private var auth = XiaomiAuth()
    private val http = OkHttpClient()
    private var paymentWatchJob: Job? = null
    private var paymentWatchGeneration = 0

    fun restore(context: Context) {
        // LaunchedEffect dapat dipanggil ulang sebelum recompose memakai state
        // terbaru; restore bersifat sinkron sehingga guard ini membuatnya idempotent.
        if (state.restored) return
        val sessions = SessionPrefs.loadSessions(context)
        if (sessions.isNotEmpty()) {
            // Normalisasi format lama (satu sesi) ke daftar.
            SessionPrefs.saveSessions(context, sessions)
        }
        state = state.copy(
            restored = true,
            authToken = SessionPrefs.authToken(context),
            email = SessionPrefs.clientEmail(context),
            sessions = sessions,
        )
        if (state.authToken.isNotEmpty()) {
            refreshDashboard()
        }
    }

    /** Muat saldo credit dan daftar akun dari server. */
    fun refreshDashboard() {
        val current = state
        if (current.authToken.isBlank() || current.dashboardLoading) {
            return
        }
        fetchPendingInvoices()
        state = current.copy(dashboardLoading = true, error = null)
        scope.launch {
            val response = authorizedCall(current.authToken, "/v1/me", null)
            val result = try {
                JSONObject(response)
            } catch (_: Exception) {
                null
            }
            if (result?.optBoolean("ok") == true) {
                val array = result.optJSONArray("accounts")
                val accounts = buildList {
                    for (index in 0 until (array?.length() ?: 0)) {
                        val item = array?.optJSONObject(index) ?: continue
                        val last = item.optJSONObject("last_war")
                        add(
                            ClientAccount(
                                label = item.optString("label"),
                                xiaomiUserId = item.optString("xiaomi_user_id")
                                    .takeIf { it.isNotEmpty() },
                                lastStatus = last?.optString("status")
                                    ?.takeIf { it.isNotEmpty() },
                                lastMessage = last?.optString("message")
                                    ?.takeIf { it.isNotEmpty() },
                                warDate = last?.optString("war_date")
                                    ?.takeIf { it.isNotEmpty() },
                            ),
                        )
                    }
                }
                state = state.copy(
                    dashboardLoading = false,
                    dashboardLoaded = true,
                    credits = result.optLong("credits"),
                    email = result.optString("email").ifEmpty { state.email },
                    accounts = accounts,
                    maxAccounts = result.optInt("max_accounts", 0)
                        .takeIf { it > 0 } ?: state.maxAccounts,
                    error = null,
                )
                refreshPackages()
            } else {
                state = state.copy(
                    dashboardLoading = false,
                    error = result?.optString("message").orEmpty()
                        .ifEmpty { response.ifEmpty { "Tidak ada respons server." } },
                )
            }
        }
    }

    /** Jadwalkan war untuk satu akun Mi milik klien. */
    fun startWar(label: String) {
        val current = state
        if (current.authToken.isBlank()) {
            return
        }
        if (current.credits <= 0) {
            state = current.copy(
                error = "Saldo credit habis. Hubungi admin untuk menambah credit.",
                status = null,
            )
            return
        }
        state = current.copy(
            dashboardLoading = true,
            error = null,
            status = "Menjadwalkan war...",
        )
        scope.launch {
            val body = JSONObject().put("label", label).toString()
            val response = authorizedCall(current.authToken, "/v1/war", body)
            val result = try {
                JSONObject(response)
            } catch (_: Exception) {
                null
            }
            val ok = result?.optBoolean("ok") == true
            val message = result?.optString("message").orEmpty()
                .ifEmpty { response.ifEmpty { "Tidak ada respons server." } }
            state = state.copy(
                dashboardLoading = false,
                status = if (ok) message else null,
                error = if (ok) null else message,
            )
            if (ok) {
                refreshDashboard()
            }
        }
    }

    /** Muat daftar paket aktif dari server. */
    fun refreshPackages() {
        val current = state
        if (current.authToken.isBlank() || current.packagesLoading) return
        state = current.copy(packagesLoading = true)
        scope.launch {
            val response = authorizedCall(current.authToken, "/v1/packages", null)
            val result = try {
                JSONObject(response)
            } catch (_: Exception) {
                null
            }
            if (result?.optBoolean("ok") == true) {
                val array = result.optJSONArray("packages")
                val packages = buildList {
                    for (index in 0 until (array?.length() ?: 0)) {
                        val item = array?.optJSONObject(index) ?: continue
                        add(
                            CreditPackageUi(
                                id = item.optLong("id"),
                                name = item.optString("name"),
                                credits = item.optLong("credits"),
                                priceIdr = item.optLong("price_idr"),
                            ),
                        )
                    }
                }
                state = state.copy(packagesLoading = false, packages = packages)
            } else {
                state = state.copy(packagesLoading = false)
            }
        }
    }


    fun fetchPendingInvoices() {
        val token = state.authToken
        if (token.isBlank()) return
        state = state.copy(pendingInvoicesLoading = true)
        scope.launch {
            val response = authorizedCall(token, "/v1/invoices/pending", null)
            val result = try { JSONObject(response) } catch (_: Exception) { null }
            val list = if (result?.optBoolean("ok") == true) {
                val arr = result.optJSONArray("invoices")
                val items = mutableListOf<PendingInvoiceServerUi>()
                if (arr != null) {
                    for (i in 0 until arr.length()) {
                        val item = arr.optJSONObject(i) ?: continue
                        items.add(
                            PendingInvoiceServerUi(
                                invoiceId = item.optLong("invoice_id"),
                                packageId = item.optLong("package_id"),
                                packageName = item.optString("package_name"),
                                credits = item.optLong("credits"),
                                amountIdr = item.optLong("amount_idr"),
                                expiresAtMs = item.optLong("expires_at_ms", 0L).takeIf { it > 0 },
                                orderId = item.optString("order_id").takeIf { it.isNotEmpty() },
                            ),
                        )
                    }
                }
                items
            } else {
                state.pendingInvoices
            }
            state = state.copy(pendingInvoicesLoading = false, pendingInvoices = list)
        }
    }

    fun cancelPendingInvoice(invoiceId: Long) {
        val token = state.authToken
        if (token.isBlank()) return
        scope.launch {
            val body = JSONObject().put("invoice_id", invoiceId).toString()
            val response = authorizedCall(token, "/v1/invoices/cancel", body)
            val result = try { JSONObject(response) } catch (_: Exception) { null }
            val ok = result?.optBoolean("ok") == true
            val message = result?.optString("message").orEmpty()
                .ifEmpty { if (ok) "Invoice dibatalkan." else "Gagal membatalkan invoice." }
            if (ok) {
                val closingCurrent = state.pendingInvoice?.invoiceId == invoiceId
                if (closingCurrent) {
                    paymentWatchGeneration++
                    paymentWatchJob?.cancel()
                }
                state = state.copy(
                    status = message,
                    error = null,
                    pendingInvoice = if (closingCurrent) null else state.pendingInvoice,
                    watchingPayment = if (closingCurrent) false else state.watchingPayment,
                )
                fetchPendingInvoices()
            } else {
                state = state.copy(error = message)
            }
        }
    }

    /** Buka lagi QR invoice pending tanpa membuat charge baru. */
    fun resumePendingInvoice(inv: PendingInvoiceServerUi) {
        val pkg = CreditPackageUi(
            id = inv.packageId,
            name = inv.packageName.ifBlank {
                state.packages.firstOrNull { it.id == inv.packageId }?.name ?: "Paket"
            },
            credits = inv.credits,
            priceIdr = inv.amountIdr,
        )
        buyPackage(pkg, resuming = true)
    }

    /** Buat invoice + charge Mockara Gateway untuk satu paket lalu pantau pembayarannya. */
    fun buyPackage(pkg: CreditPackageUi, resuming: Boolean = false) {
        val current = state
        if (current.authToken.isBlank() || current.buyingPackageId != null) return
        val creditsBefore = current.credits
        state = current.copy(
            buyingPackageId = pkg.id,
            pendingInvoice = null,
            error = null,
            status = if (resuming) "Melanjutkan pembayaran..." else "Membuat invoice...",
        )
        scope.launch {
            val body = JSONObject()
                .put("package_id", pkg.id)
                .toString()
            val response = authorizedCall(current.authToken, "/v1/pay/mockara", body)
            val result = try {
                JSONObject(response)
            } catch (_: Exception) {
                null
            }
            val ok = result?.optBoolean("ok") == true
            val amount = result?.optLong("amount_idr", 0L) ?: 0L
            if (ok && amount > 0) {
                val invoice = PendingInvoiceUi(
                    invoiceId = result.optLong("invoice_id"),
                    packageId = pkg.id,
                    packageName = pkg.name,
                    credits = result.optLong("credits", pkg.credits)
                        .takeIf { it > 0 } ?: pkg.credits,
                    amountIdr = amount,
                    creditsBefore = creditsBefore,
                    qrPayload = result.optString("qr_payload")
                        .takeIf { it.isNotEmpty() },
                    qrKind = result.optString("qr_kind").ifEmpty { "dynamic" },
                    expiresAtMs = result.optLong("invoice_expires_at_ms", 0L)
                        .takeIf { it > 0 },
                )
                state = state.copy(
                    buyingPackageId = null,
                    pendingInvoice = invoice,
                    // Paket lain yang pending sudah dibatalkan server saat paket ini dibuat.
                    pendingInvoices = state.pendingInvoices.filter { it.packageId == pkg.id },
                    status = result.optString("message").orEmpty()
                        .ifEmpty { "Invoice dibuat. Bayar nominalnya ke QRIS." },
                    error = null,
                )
                startPaymentWatch(invoice)
                fetchPendingInvoices()
            } else {
                val message = result?.optString("message").orEmpty()
                    .ifEmpty { response.ifEmpty { "Tidak ada respons server." } }
                state = state.copy(
                    buyingPackageId = null,
                    pendingInvoice = null,
                    status = null,
                    error = message,
                )
            }
        }
    }

    private fun startPaymentWatch(invoice: PendingInvoiceUi) {
        paymentWatchJob?.cancel()
        val generation = ++paymentWatchGeneration
        state = state.copy(watchingPayment = true)
        paymentWatchJob = scope.launch {
            repeat(24) {
                delay(5_000)
                if (generation != paymentWatchGeneration) return@launch
                val balance = fetchBalance(state.authToken)
                if (balance != null && balance > invoice.creditsBefore) {
                    if (generation == paymentWatchGeneration) {
                        state = state.copy(
                            credits = balance,
                            pendingInvoice = null,
                            watchingPayment = false,
                            status = "Pembayaran terkonfirmasi. Credit ditambahkan.",
                            error = null,
                        )
                        refreshDashboard()
                    }
                    return@launch
                }
            }
            if (generation == paymentWatchGeneration) {
                state = state.copy(watchingPayment = false)
            }
        }
    }

    /** Sekali cek manual: saldo sudah bertambah? Dipakai tombol "Saya sudah bayar". */
    fun checkPaymentNow() {
        val invoice = state.pendingInvoice ?: return
        val token = state.authToken
        if (token.isBlank()) return
        scope.launch {
            val balance = fetchBalance(token)
            if (balance != null && balance > invoice.creditsBefore) {
                onPaymentConfirmed(invoice, balance)
            } else {
                state = state.copy(
                    error = "Pembayaran belum terdeteksi. Pastikan nominal dibayar persis.",
                )
            }
        }
    }

    private fun onPaymentConfirmed(invoice: PendingInvoiceUi, balance: Long) {
        paymentWatchGeneration++
        paymentWatchJob?.cancel()
        state = state.copy(
            credits = balance,
            pendingInvoice = null,
            watchingPayment = false,
            status = "Pembayaran terkonfirmasi. Credit ditambahkan.",
            error = null,
        )
        refreshDashboard()
    }

    /** Tutup dialog invoice tanpa membatalkan invoice di server. */
    fun dismissPendingInvoice() {
        paymentWatchGeneration++
        paymentWatchJob?.cancel()
        state = state.copy(pendingInvoice = null, watchingPayment = false)
    }

    private suspend fun fetchBalance(token: String): Long? {
        val response = authorizedCall(token, "/v1/me", null)
        val result = try {
            JSONObject(response)
        } catch (_: Exception) {
            null
        }
        return if (result?.optBoolean("ok") == true) result.optLong("credits") else null
    }


    private suspend fun authorizedCall(token: String, path: String, body: String?): String =
        withContext(Dispatchers.IO) {
            try {
                val builder = Request.Builder()
                    .url("$SERVER_URL$path")
                    .header("Authorization", "Bearer $token")
                val request = if (body == null) {
                    builder.get().build()
                } else {
                    builder.post(body.toRequestBody("application/json".toMediaType())).build()
                }
                http.newCall(request).execute().use { it.body.string() }
            } catch (_: Exception) {
                // Jaringan gagal: pemanggil menampilkan pesan "tidak ada respons".
                ""
            }
        }

    /** Hapus pesan yang sudah ditampilkan, supaya tidak muncul lagi saat recompose. */
    fun clearMessage() {
        state = state.copy(status = null, error = null)
    }

    /** Aksi kelola akun Mi (rename/hapus) ke server lalu segarkan dashboard. */
    private fun submitAccountAction(progress: String, path: String, body: JSONObject) {
        val current = state
        if (current.authToken.isBlank()) return
        state = current.copy(dashboardLoading = true, error = null, status = progress)
        scope.launch {
            val response = authorizedCall(current.authToken, path, body.toString())
            val result = try {
                JSONObject(response)
            } catch (_: Exception) {
                null
            }
            val ok = result?.optBoolean("ok") == true
            val message = result?.optString("message").orEmpty()
                .ifEmpty { response.ifEmpty { "Tidak ada respons server." } }
            state = state.copy(
                dashboardLoading = false,
                status = if (ok) message else null,
                error = if (ok) null else message,
            )
            if (ok) {
                refreshDashboard()
            }
        }
    }

    fun renameAccount(label: String, newLabel: String) {
        val name = newLabel.trim()
        if (name.isEmpty()) {
            state = state.copy(error = "Nama akun tidak boleh kosong.", status = null)
            return
        }
        if (name.length > MAX_ACCOUNT_NAME) {
            state = state.copy(error = "Nama akun maksimal $MAX_ACCOUNT_NAME karakter.", status = null)
            return
        }
        submitAccountAction(
            "Mengganti nama akun...",
            "/v1/account/rename",
            JSONObject().put("label", label).put("name", name),
        )
    }

    fun removeAccount(label: String) {
        submitAccountAction(
            "Menghapus akun...",
            "/v1/account/remove",
            JSONObject().put("label", label),
        )
    }

    fun updateAuthEmail(value: String) {
        state = state.copy(authEmail = value)
    }

    fun updateAuthPassword(value: String) {
        state = state.copy(authPassword = value)
    }

    fun toggleAuthMode() {
        state = state.copy(registerMode = !state.registerMode, error = null, status = null)
    }

    /** Login atau daftar akun klien (email + password). */
    fun submitAuth(context: Context) {
        val current = state
        val email = current.authEmail.trim()
        if (!email.contains('@')) {
            state = current.copy(error = "Masukkan email yang valid.", status = null)
            return
        }
        if (current.authPassword.length < 8) {
            state = current.copy(error = "Password minimal 8 karakter.", status = null)
            return
        }

        state = current.copy(
            loading = true,
            error = null,
            status = if (current.registerMode) "Mendaftarkan akun..." else "Masuk ke akun...",
        )
        scope.launch {
            val endpoint = if (current.registerMode) "/v1/auth/register" else "/v1/auth/login"
            val response = withContext(Dispatchers.IO) {
                try {
                    val body = JSONObject()
                        .put("email", email)
                        .put("password", current.authPassword)
                        .toString()
                    val request = Request.Builder()
                        .url("$SERVER_URL$endpoint")
                        .post(body.toRequestBody("application/json".toMediaType()))
                        .build()
                    http.newCall(request).execute().use { it.body.string() }
                } catch (_: Exception) {
                    ""
                }
            }
            val result = try {
                JSONObject(response)
            } catch (_: Exception) {
                null
            }
            val ok = result?.optBoolean("ok") == true
            val token = result?.optString("token").orEmpty()
            if (ok && token.isNotEmpty()) {
                SessionPrefs.saveAuth(context, token, email)
                state = state.copy(
                    loading = false,
                    authToken = token,
                    email = email,
                    authPassword = "",
                    status = "Berhasil masuk.",
                    error = null,
                )
                refreshDashboard()
            } else {
                state = state.copy(
                    loading = false,
                    status = null,
                    error = result?.optString("message").orEmpty().ifEmpty {
                        response.ifEmpty { "Tidak ada respons server." }
                    },
                )
            }
        }
    }

    fun logoutClient(context: Context) {
        SessionPrefs.clear(context)
        SessionPrefs.clearAuth(context)
        auth.reset()
        state = LoginUiState(restored = true)
    }

    fun updateUsername(value: String) {
        state = state.copy(username = value)
    }

    fun updatePassword(value: String) {
        state = state.copy(password = value)
    }

    fun login(context: Context) {
        val current = state
        if (current.username.isBlank() || current.password.isBlank()) {
            state = current.copy(error = "Isi akun dan password Mi.", status = null)
            return
        }
        state = current.copy(loading = true, error = null, status = "Masuk ke akun Mi...")
        scope.launch {
            val event = auth.login(current.username.trim(), current.password)
            state = state.copy(loading = false, password = "")
            handle(context, event)
        }
    }

    fun submitCaptcha(context: Context, code: String) {
        val purpose = state.captchaPurpose ?: return
        if (code.isBlank()) return
        // Gambar tetap tampil sampai hasil datang; kode baru menggantinya bila salah.
        state = state.copy(loading = true, error = null, captchaError = false)
        scope.launch {
            val event = if (purpose == CaptchaPurpose.LOGIN) {
                auth.submitLoginCaptcha(code)
            } else {
                auth.submitSendCaptcha(code)
            }
            state = state.copy(loading = false)
            if (event !is AuthEvent.Captcha) {
                state = state.copy(captcha = null, captchaError = false, captchaPurpose = null)
            }
            handle(context, event)
        }
    }

    fun chooseVerify(context: Context, option: Int) {
        val addressType = when (option) {
            4 -> "PH"
            8 -> "EM"
            else -> {
                state = state.copy(
                    error = "Metode verifikasi ini tidak didukung aplikasi.",
                    status = null,
                )
                return
            }
        }
        // Dialog tetap terbuka sampai kode benar-benar terkirim; error tampil inline.
        state = state.copy(
            loading = true,
            sendingCode = true,
            addressType = addressType,
            error = null,
        )
        scope.launch {
            val event = auth.sendCode(addressType)
            state = state.copy(loading = false, sendingCode = false)
            handle(context, event)
        }
    }

    fun submitVerifyCode(context: Context, code: String) {
        val addressType = state.addressType ?: return
        if (code.isBlank()) return
        state = state.copy(loading = true, sendingCode = false, error = null)
        scope.launch {
            val event = auth.verifyCode(addressType, code)
            state = state.copy(loading = false)
            handle(context, event)
        }
    }

    fun resendCode(context: Context) {
        val addressType = state.addressType ?: return
        state = state.copy(loading = true, sendingCode = true, error = null)
        scope.launch {
            val event = auth.sendCode(addressType)
            state = state.copy(loading = false, sendingCode = false)
            handle(context, event)
        }
    }

    fun dismissCaptcha() {
        state = state.copy(
            captcha = null,
            captchaError = false,
            captchaPurpose = null,
            error = null,
        )
    }

    fun dismissVerify() {
        state = state.copy(verifyOptions = null, error = null)
    }

    fun dismissCode() {
        state = state.copy(
            codeSent = false,
            error = null,
            remaining = null,
            addressType = null,
        )
    }

    /** Buka form login untuk menambah akun Mi tanpa mengeluarkan sesi yang ada. */
    fun addAccount() {
        val current = state
        if (current.sessions.size >= current.maxAccounts) {
            state = current.copy(
                error = "Batas ${current.maxAccounts} akun Mi tercapai.",
                status = null,
            )
            return
        }
        auth.reset()
        state = current.copy(
            addingSession = true,
            username = "",
            password = "",
            error = null,
            status = null,
        )
    }

    fun cancelAdd() {
        state = state.copy(
            addingSession = false,
            username = "",
            password = "",
            error = null,
        )
    }

    /** Hapus satu sesi Mi dari perangkat saja; akun di server tidak dihapus. */
    fun removeSession(context: Context, userId: String) {
        val next = state.sessions.filterNot { it.userId == userId }
        SessionPrefs.saveSessions(context, next)
        state = state.copy(sessions = next)
    }

    fun send(context: Context, userId: String) {
        val current = state
        if (current.authToken.isBlank()) {
            state = current.copy(error = "Masuk akun klien dulu.", status = null)
            return
        }
        val stored = current.sessions.firstOrNull { it.userId == userId } ?: return
        if (stored.sent) return
        val session = PassTokenSession(stored.userId, stored.passToken, stored.deviceId)

        state = current.copy(
            loading = true,
            sendingUserId = userId,
            error = null,
            status = "Mengambil service token...",
        )
        scope.launch {
            var warning: String? = null
            val service = try {
                auth.serviceLogin(session)
            } catch (error: Exception) {
                warning = "Service token gagal: ${error.message}"
                null
            }
            val payload = SessionCrypto.encryptPayload(
                current.authToken,
                session,
                service?.cookies ?: emptyMap(),
                stored.hint,
            )

            state = state.copy(status = "Mengirim sesi ke server...")
            val body = JSONObject()
                .put("payload", payload)
                .toString()
            val response = authorizedCall(current.authToken, "/v1/session", body)

            val result = try {
                JSONObject(response)
            } catch (_: Exception) {
                null
            }
            val ok = result?.optBoolean("ok") == true
            val message = result?.optString("message").orEmpty().ifEmpty {
                response.ifEmpty { "Tidak ada respons server." }
            }
            val combined = if (warning == null) message else "$message ($warning)"
            state = state.copy(
                loading = false,
                sendingUserId = null,
                status = if (ok) combined else null,
                error = if (ok) null else combined,
            )
            if (ok) {
                val next = state.sessions.map {
                    if (it.userId == stored.userId) it.copy(sent = true) else it
                }
                SessionPrefs.saveSessions(context, next)
                state = state.copy(sessions = next)
                refreshDashboard()
            }
        }
    }

    private fun handle(context: Context, event: AuthEvent) {
        when (event) {
            is AuthEvent.Done -> {
                val entry = StoredMiSession(
                    userId = event.session.userId,
                    passToken = event.session.passToken,
                    deviceId = event.session.deviceId,
                    hint = state.username.trim(),
                    sent = false,
                )
                val without = state.sessions.filterNot { it.userId == entry.userId }
                val next = if (without.size < state.maxAccounts) {
                    without + entry
                } else {
                    // Slot penuh: buang sesi terlama.
                    without.drop(1) + entry
                }
                SessionPrefs.saveSessions(context, next)
                state = state.copy(
                    sessions = next,
                    addingSession = false,
                    username = "",
                    password = "",
                    status = "Akun Mi terhubung.",
                    error = null,
                    captcha = null,
                    captchaError = false,
                    captchaPurpose = null,
                    codeSent = false,
                    verifyOptions = null,
                    remaining = null,
                    addressType = null,
                    sendingCode = false,
                )
            }
            is AuthEvent.Captcha -> state = state.copy(
                captcha = decode(event.image),
                captchaError = event.error,
                captchaPurpose = event.purpose,
                status = null,
                error = null,
            )
            is AuthEvent.Verify -> state = state.copy(
                verifyOptions = event.options,
                codeSent = false,
                remaining = null,
                addressType = null,
                captcha = null,
                captchaError = false,
                captchaPurpose = null,
                status = null,
                error = null,
            )
            is AuthEvent.CodeSent -> state = state.copy(
                verifyOptions = null,
                codeSent = true,
                addressType = event.addressType,
                remaining = event.remaining,
                codeGeneration = state.codeGeneration + 1,
                sendingCode = false,
                captcha = null,
                captchaError = false,
                captchaPurpose = null,
                status = null,
                error = null,
            )
            is AuthEvent.WrongCode -> state = state.copy(error = event.message, status = null)
            is AuthEvent.Error -> state = state.copy(error = event.message, status = null)
        }
    }

    private fun decode(bytes: ByteArray): ImageBitmap? =
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()

    companion object {
        private const val SERVER_URL = "https://mi.mockara.my.id"
        private const val MAX_ACCOUNT_NAME = 32
    }
}
