package id.miwar.login

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.graphics.Bitmap
import android.content.ContentValues
import android.graphics.Color as AndroidColor
import android.media.MediaScannerConnection
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import java.io.File
import androidx.activity.compose.BackHandler
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collect

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MiWarApp(controller: LoginController) {
    val context = LocalContext.current
    val state = controller.state
    val snackbarHostState = remember { SnackbarHostState() }
    val scrollState = rememberScrollState()
    val bringIntoView = remember { BringIntoViewRequester() }
    var confirmLogout by remember { mutableStateOf(false) }
    var selectedTab by remember { mutableIntStateOf(0) }
    val haptic = LocalHapticFeedback.current
    val busy = state.loading || state.dashboardLoading

    LaunchedEffect(Unit) { controller.restore(context) }

    // Saat form tambah akun dibuka, gulirkan supaya langsung terlihat.
    LaunchedEffect(state.addingSession) {
        if (state.addingSession) {
            runCatching { bringIntoView.bringIntoView() }
        }
    }

    BackHandler(enabled = state.addingSession) {
        if (!state.loading) controller.cancelAdd()
    }

    // Umpan balik global: satu pesan terakhir, tanpa menumpuk antrean.
    // Saat dialog aktif, error ditampilkan inline di dialog (jangan dobel).
    val dialogActive = state.captcha != null || state.verifyOptions != null || state.codeSent
    LaunchedEffect(
        state.status,
        state.error,
        state.loading,
        state.dashboardLoading,
        dialogActive,
    ) {
        if (!state.loading && !state.dashboardLoading && !dialogActive) {
            val message = state.error ?: state.status
            if (message != null) {
                snackbarHostState.showSnackbar(
                    message = message,
                    duration = if (state.error != null) {
                        SnackbarDuration.Long
                    } else {
                        SnackbarDuration.Short
                    },
                )
                controller.clearMessage()
            }
        }
    }

    MiwarTheme {
        Scaffold(
            containerColor = MaterialTheme.colorScheme.background,
            topBar = {
                Column {
                    AppTopBar(
                        state = state,
                        busy = busy,
                        onLogout = { confirmLogout = true },
                    )
                    if (state.authToken.isNotEmpty()) {
                        val tabs = listOf("Beranda", "Akun Mi", "Beli Credit")
                        SingleChoiceSegmentedButtonRow(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 16.dp, vertical = 8.dp),
                        ) {
                            tabs.forEachIndexed { index, label ->
                                SegmentedButton(
                                    selected = selectedTab == index,
                                    onClick = {
                                        selectedTab = index
                                        haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                    },
                                    shape = SegmentedButtonDefaults.itemShape(
                                        index = index,
                                        count = tabs.size,
                                    ),
                                ) {
                                    Text(label, maxLines = 1)
                                }
                            }
                        }
                    }
                }
            },
            snackbarHost = {
                SnackbarHost(
                    snackbarHostState,
                    modifier = Modifier.imePadding(),
                ) { data ->
                    Snackbar(
                        snackbarData = data,
                        shape = MaterialTheme.shapes.medium,
                    )
                }
            },
        ) { padding ->
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding)
                    .imePadding(),
            ) {
              PullToRefreshBox(
                isRefreshing = state.dashboardLoading,
                onRefresh = {
                    controller.refreshDashboard()
                    controller.refreshPackages()
                },
                modifier = Modifier.fillMaxSize(),
              ) {
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .verticalScroll(scrollState),
                    contentAlignment = Alignment.TopCenter,
                ) {
                    Column(
                        modifier = Modifier
                            .widthIn(max = 560.dp)
                            .fillMaxWidth()
                            .padding(horizontal = 16.dp, vertical = 12.dp),
                        verticalArrangement = Arrangement.spacedBy(14.dp),
                    ) {
                        when {
                            !state.restored -> {
                                BrandHero()
                                Column(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .padding(vertical = 24.dp),
                                    horizontalAlignment = Alignment.CenterHorizontally,
                                    verticalArrangement = Arrangement.spacedBy(10.dp),
                                ) {
                                    CircularProgressIndicator(
                                        modifier = Modifier.size(28.dp),
                                        strokeWidth = 3.dp,
                                    )
                                    Text(
                                        "Menyiapkan sesi...",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                            }
                            state.authToken.isEmpty() -> {
                                BrandHero()
                                AuthCard(controller)
                            }
                            else -> {
                                Crossfade(
                                    targetState = selectedTab,
                                    animationSpec = tween(220),
                                    label = "tabContent",
                                ) { tab ->
                                    when (tab) {
                                    1 -> {
                                        if (state.sessions.isNotEmpty()) {
                                            MiAccountsCard(controller)
                                        }
                                        if (state.sessions.isEmpty() || state.addingSession) {
                                            LoginCard(
                                                controller = controller,
                                                modifier = Modifier.bringIntoViewRequester(bringIntoView),
                                            )
                                        }
                                    }
                                    2 -> BuyCreditCard(controller)
                                    else -> DashboardCard(controller)
                                    }
                                }
                            }
                        }
                    }
                }
              }
                // Indikator melayang di tepi atas agar konten tidak meloncat.
                if (state.loading) {
                    LinearProgressIndicator(
                        modifier = Modifier
                            .fillMaxWidth()
                            .align(Alignment.TopCenter),
                        color = MaterialTheme.colorScheme.primary,
                        trackColor = Color.Transparent,
                    )
                }
            }
        }

        val captcha = state.captcha
        val verifyOptions = state.verifyOptions
        when {
            captcha != null -> CaptchaDialog(controller)
            verifyOptions != null -> VerifyDialog(controller, verifyOptions)
            state.codeSent -> CodeDialog(controller)
        }

        if (confirmLogout) {
            AlertDialog(
                onDismissRequest = { confirmLogout = false },
                shape = MaterialTheme.shapes.extraLarge,
                title = { Text("Keluar dari akun klien?") },
                text = {
                    val emailNote = if (state.email.isNotBlank()) {
                        "Anda akan keluar dari ${state.email}. "
                    } else {
                        ""
                    }
                    Text("${emailNote}Sesi Mi yang tersimpan di perangkat ini juga akan dihapus.")
                },
                confirmButton = {
                    TextButton(
                        onClick = {
                            confirmLogout = false
                            controller.logoutClient(context)
                        },
                    ) {
                        Text("Keluar", color = MaterialTheme.colorScheme.error)
                    }
                },
                dismissButton = {
                    TextButton(onClick = { confirmLogout = false }) { Text("Batal") }
                },
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AppTopBar(
    state: LoginUiState,
    busy: Boolean,
    onLogout: () -> Unit,
) {
    CenterAlignedTopAppBar(
        colors = TopAppBarDefaults.topAppBarColors(
            containerColor = MaterialTheme.colorScheme.background,
        ),
        navigationIcon = {
            Surface(
                shape = CircleShape,
                color = MaterialTheme.colorScheme.primaryContainer,
                contentColor = MaterialTheme.colorScheme.onPrimaryContainer,
                modifier = Modifier.padding(start = 12.dp).size(36.dp),
            ) {
                Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Text(
                        (state.email.firstOrNull() ?: 'M').uppercase(),
                        style = MaterialTheme.typography.labelLarge,
                        fontWeight = FontWeight.SemiBold,
                        color = MaterialTheme.colorScheme.onPrimaryContainer,
                    )
                }
            }
        },
        title = {
            Column(
                modifier = Modifier.fillMaxWidth(),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(
                    "Miunlock War",
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                )
                if (state.authToken.isNotEmpty() && state.email.isNotEmpty()) {
                    Text(
                        state.email,
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        textAlign = TextAlign.Center,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }
        },
        actions = {
            if (state.authToken.isNotEmpty()) {
                TextButton(onClick = onLogout, enabled = !busy) {
                    Text("Keluar")
                }
            }
        },
    )
}

@Composable
private fun AppCard(
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    Card(
        modifier = modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.large,
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
        elevation = CardDefaults.cardElevation(defaultElevation = 0.dp),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(18.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
            content = content,
        )
    }
}

@Composable
private fun ButtonLabel(
    text: String,
    loading: Boolean = false,
    loadingText: String = text,
) {
    if (loading) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            CircularProgressIndicator(
                modifier = Modifier.size(16.dp),
                strokeWidth = 2.dp,
                color = LocalContentColor.current,
            )
            Text(loadingText)
        }
    } else {
        Text(text)
    }
}

@Composable
private fun InlineError(message: String, modifier: Modifier = Modifier) {
    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.small,
        color = MaterialTheme.colorScheme.errorContainer,
        contentColor = MaterialTheme.colorScheme.onErrorContainer,
    ) {
        Text(
            message,
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onErrorContainer,
        )
    }
}

@Composable
private fun InfoNote(
    text: String,
    modifier: Modifier = Modifier,
    maxLines: Int = Int.MAX_VALUE,
) {
    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.small,
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.7f)),
    ) {
        Text(
            text,
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = maxLines,
            overflow = if (maxLines == Int.MAX_VALUE) {
                TextOverflow.Clip
            } else {
                TextOverflow.Ellipsis
            },
        )
    }
}

@Composable
private fun BrandHero() {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 8.dp, bottom = 2.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Surface(
            shape = CircleShape,
            color = MaterialTheme.colorScheme.primaryContainer,
            border = BorderStroke(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.12f)),
            modifier = Modifier.size(64.dp),
        ) {
            Image(
                painter = painterResource(R.drawable.ic_launcher_foreground),
                contentDescription = null,
                colorFilter = ColorFilter.tint(MaterialTheme.colorScheme.primary),
                modifier = Modifier
                    .padding(12.dp)
                    .fillMaxSize(),
            )
        }
        Text(
            "Miunlock War",
            style = MaterialTheme.typography.headlineSmall,
            fontWeight = FontWeight.SemiBold,
            textAlign = TextAlign.Center,
        )
        Text(
            "Masuk akun Mi, kirim sesinya, lalu jadwalkan war.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )
        Surface(
            shape = CircleShape,
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
        ) {
            Text(
                "Versi ${BuildConfig.VERSION_NAME}",
                modifier = Modifier.padding(horizontal = 10.dp, vertical = 3.dp),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AuthCard(controller: LoginController) {
    val state = controller.state
    val context = LocalContext.current
    val focusManager = LocalFocusManager.current

    AppCard {
        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(
                if (state.registerMode) "Daftar akun klien" else "Masuk akun klien",
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.semantics { heading() },
            )
            Text(
                if (state.registerMode) {
                    "Buat akun dengan email dan password minimal 8 karakter."
                } else {
                    "Masuk untuk mengelola credit dan menjadwalkan war."
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        OutlinedTextField(
            value = state.authEmail,
            onValueChange = controller::updateAuthEmail,
            label = { Text("Email") },
            singleLine = true,
            enabled = !state.loading,
            keyboardOptions = KeyboardOptions(
                keyboardType = KeyboardType.Email,
                imeAction = ImeAction.Next,
                autoCorrectEnabled = false,
                capitalization = KeyboardCapitalization.None,
            ),
            keyboardActions = KeyboardActions(
                onNext = { focusManager.moveFocus(FocusDirection.Down) },
            ),
            modifier = Modifier.fillMaxWidth(),
        )
        PasswordField(
            value = state.authPassword,
            onValueChange = controller::updateAuthPassword,
            label = "Password",
            enabled = !state.loading,
            onDone = {
                focusManager.clearFocus()
                controller.submitAuth(context)
            },
        )
        Button(
            onClick = {
                focusManager.clearFocus()
                controller.submitAuth(context)
            },
            enabled = !state.loading &&
                state.authEmail.isNotBlank() &&
                state.authPassword.isNotBlank(),
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 48.dp),
        ) {
            ButtonLabel(
                text = if (state.registerMode) "Daftar" else "Masuk",
                loading = state.loading,
                loadingText = if (state.registerMode) "Mendaftar..." else "Memproses...",
            )
        }
        SingleChoiceSegmentedButtonRow(modifier = Modifier.fillMaxWidth()) {
            SegmentedButton(
                selected = !state.registerMode,
                onClick = { if (state.registerMode) controller.toggleAuthMode() },
                enabled = !state.loading,
                shape = SegmentedButtonDefaults.itemShape(index = 0, count = 2),
            ) {
                Text("Masuk")
            }
            SegmentedButton(
                selected = state.registerMode,
                onClick = { if (!state.registerMode) controller.toggleAuthMode() },
                enabled = !state.loading,
                shape = SegmentedButtonDefaults.itemShape(index = 1, count = 2),
            ) {
                Text("Daftar")
            }
        }
    }
}

@Composable
private fun LoginCard(controller: LoginController, modifier: Modifier = Modifier) {
    val state = controller.state
    val context = LocalContext.current
    val focusManager = LocalFocusManager.current
    val focusRequester = remember { FocusRequester() }

    LaunchedEffect(state.addingSession) {
        if (state.addingSession) {
            focusRequester.requestFocus()
        }
    }

    AppCard(modifier = modifier) {
        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(
                if (state.addingSession) "Tambah akun Mi" else "Masuk akun Mi",
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.semantics { heading() },
            )
            Text(
                "Kode verifikasi diminta bila akun memakai 2FA.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        OutlinedTextField(
            value = state.username,
            onValueChange = controller::updateUsername,
            label = { Text("Akun Mi") },
            placeholder = { Text("Email, nomor HP, atau ID Mi") },
            singleLine = true,
            enabled = !state.loading,
            keyboardOptions = KeyboardOptions(
                keyboardType = KeyboardType.Text,
                imeAction = ImeAction.Next,
                autoCorrectEnabled = false,
                capitalization = KeyboardCapitalization.None,
            ),
            keyboardActions = KeyboardActions(
                onNext = { focusManager.moveFocus(FocusDirection.Down) },
            ),
            modifier = Modifier
                .fillMaxWidth()
                .focusRequester(focusRequester),
        )
        PasswordField(
            value = state.password,
            onValueChange = controller::updatePassword,
            label = "Password Mi",
            enabled = !state.loading,
            onDone = {
                focusManager.clearFocus()
                controller.login(context)
            },
        )
        Button(
            onClick = {
                focusManager.clearFocus()
                controller.login(context)
            },
            enabled = !state.loading &&
                state.username.isNotBlank() &&
                state.password.isNotBlank(),
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 48.dp),
        ) {
            ButtonLabel(
                text = "Masuk akun Mi",
                loading = state.loading,
                loadingText = "Memproses...",
            )
        }
        if (state.addingSession) {
            TextButton(
                onClick = {
                    focusManager.clearFocus()
                    controller.cancelAdd()
                },
                enabled = !state.loading,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text("Batal")
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PasswordField(
    value: String,
    onValueChange: (String) -> Unit,
    label: String,
    enabled: Boolean,
    onDone: () -> Unit,
) {
    var visible by remember { mutableStateOf(false) }
    val textState = rememberTextFieldState(value)
    // Samakan state field dengan nilai dari controller (mis. dikosongkan setelah login).
    LaunchedEffect(value) {
        if (textState.text.toString() != value) {
            textState.setTextAndPlaceCursorAtEnd(value)
        }
    }
    LaunchedEffect(textState) {
        snapshotFlow { textState.text.toString() }.collect(onValueChange)
    }
    OutlinedSecureTextField(
        state = textState,
        label = { Text(label) },
        enabled = enabled,
        trailingIcon = {
            TextButton(
                onClick = { visible = !visible },
                enabled = enabled,
                contentPadding = PaddingValues(horizontal = 8.dp),
            ) {
                Text(
                    if (visible) "Sembunyi" else "Lihat",
                    style = MaterialTheme.typography.labelMedium,
                )
            }
        },
        textObfuscationMode = if (visible) {
            TextObfuscationMode.Visible
        } else {
            TextObfuscationMode.Hidden
        },
        keyboardOptions = KeyboardOptions(
            keyboardType = KeyboardType.Password,
            imeAction = ImeAction.Done,
            autoCorrectEnabled = false,
            capitalization = KeyboardCapitalization.None,
        ),
        onKeyboardAction = { onDone() },
        modifier = Modifier.fillMaxWidth(),
    )
}

@Composable
private fun MiAccountsCard(controller: LoginController) {
    val state = controller.state
    val context = LocalContext.current
    val busy = state.loading || state.dashboardLoading
    var removeTarget by remember { mutableStateOf<StoredMiSession?>(null) }

    AppCard(modifier = Modifier.animateContentSize()) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                Text(
                    "Sesi Mi di perangkat",
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.semantics { heading() },
                )
                Text(
                    "Tersimpan hanya di perangkat ini.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Pill("${state.sessions.size}/${state.maxAccounts}", MaterialTheme.colorScheme.primary)
        }
        state.sessions.forEachIndexed { index, stored ->
            if (index > 0) HorizontalDivider()
            val title = stored.hint.ifBlank { "Akun Mi" }
            val sendingThis = busy && state.sendingUserId == stored.userId
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Column(
                        modifier = Modifier.weight(1f),
                        verticalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        Text(
                            title,
                            style = MaterialTheme.typography.titleMedium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            "ID ${stored.userId}",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    if (stored.sent) {
                        Pill("Terkirim", MaterialTheme.colorScheme.tertiary)
                    } else {
                        Button(
                            onClick = { controller.send(context, stored.userId) },
                            enabled = !busy,
                        ) {
                            ButtonLabel(
                                text = "Kirim",
                                loading = sendingThis,
                                loadingText = "Mengirim",
                            )
                        }
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        if (stored.sent) {
                            "Sesi sudah dikirim ke server."
                        } else {
                            "Sesi belum dikirim ke server."
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.weight(1f),
                    )
                    TextButton(
                        onClick = { removeTarget = stored },
                        enabled = !busy,
                    ) {
                        Text("Hapus", color = MaterialTheme.colorScheme.error)
                    }
                }
            }
        }
        OutlinedButton(
            onClick = { controller.addAccount() },
            enabled = state.sessions.size < state.maxAccounts &&
                !busy &&
                !state.addingSession,
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 48.dp),
        ) {
            Text(
                if (state.sessions.size < state.maxAccounts) {
                    "Tambah akun Mi"
                } else {
                    "Batas ${state.maxAccounts} akun tercapai"
                },
            )
        }
    }

    removeTarget?.let { target ->
        val label = target.hint.ifBlank { "ID ${target.userId}" }
        AlertDialog(
            onDismissRequest = { removeTarget = null },
            shape = MaterialTheme.shapes.extraLarge,
            title = { Text("Hapus sesi dari perangkat?") },
            text = {
                Text(
                    "Sesi \"$label\" akan dihapus dari perangkat ini. " +
                        "Akun di server tidak ikut terhapus.",
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        removeTarget = null
                        controller.removeSession(context, target.userId)
                    },
                ) {
                    Text("Hapus", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(onClick = { removeTarget = null }) { Text("Batal") }
            },
        )
    }
}

@Composable
private fun DashboardCard(controller: LoginController) {
    val state = controller.state
    val busy = state.loading || state.dashboardLoading
    var warTarget by remember { mutableStateOf<String?>(null) }
    var renameTarget by remember { mutableStateOf<ClientAccount?>(null) }
    var deleteTarget by remember { mutableStateOf<ClientAccount?>(null) }

    AppCard {
        BalancePanel(
            credits = state.credits,
            loaded = state.dashboardLoaded,
            refreshing = state.dashboardLoading,
            enabled = !busy,
            onRefresh = { controller.refreshDashboard() },
        )
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                Text(
                    "Akun Mi di server",
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.semantics { heading() },
                )
                Text(
                    "Status akun dan jadwal war.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (state.accounts.isNotEmpty()) {
                Pill("${state.accounts.size}", MaterialTheme.colorScheme.primary)
            }
        }
        if (state.accounts.isEmpty()) {
            when {
                !state.dashboardLoaded && state.dashboardLoading -> {
                    InfoNote("Memuat daftar akun...")
                }
                !state.dashboardLoaded -> {
                    InfoNote("Data akun belum dimuat. Tekan Muat ulang di atas.")
                }
                else -> {
                    EmptyState(
                        symbol = "+",
                        title = "Belum ada akun Mi",
                        message = "Tambahkan akun dari tab Akun Mi, lalu kirim sesinya ke server.",
                    )
                }
            }
        } else {
            state.accounts.forEachIndexed { index, account ->
                if (index > 0) HorizontalDivider()
                AccountRow(
                    account = account,
                    canWar = state.credits > 0,
                    busy = busy,
                    onWar = { warTarget = account.label },
                    onRename = { renameTarget = account },
                    onDelete = { deleteTarget = account },
                )
            }
        }
        InfoNote("War berjalan pukul 00:00 GMT+8 (23:00 WIB).")
    }

    warTarget?.let { label ->
        AlertDialog(
            onDismissRequest = { warTarget = null },
            shape = MaterialTheme.shapes.extraLarge,
            title = { Text("Jadwalkan war") },
            text = {
                Text(
                    "Jalankan war untuk akun \"$label\" malam ini?\n\n" +
                        "Waktu: 00:00 GMT+8 (23:00 WIB)\n" +
                        "1 credit akan ditahan.",
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        warTarget = null
                        controller.startWar(label)
                    },
                ) { Text("Jadwalkan") }
            },
            dismissButton = {
                TextButton(onClick = { warTarget = null }) { Text("Batal") }
            },
        )
    }

    renameTarget?.let { account ->
        var name by remember(account.label) { mutableStateOf(account.label) }
        val focusRequester = remember(account.label) { FocusRequester() }
        val focusManager = LocalFocusManager.current
        val trimmed = name.trim()
        val canSave = trimmed.isNotEmpty() && trimmed != account.label

        LaunchedEffect(account.label) {
            focusRequester.requestFocus()
        }

        AlertDialog(
            onDismissRequest = { renameTarget = null },
            shape = MaterialTheme.shapes.extraLarge,
            title = { Text("Ganti nama akun") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = name,
                        onValueChange = { name = it.take(32) },
                        label = { Text("Nama akun") },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(
                            imeAction = ImeAction.Done,
                            autoCorrectEnabled = false,
                        ),
                        keyboardActions = KeyboardActions(
                            onDone = {
                                if (canSave) {
                                    focusManager.clearFocus()
                                    val target = account.label
                                    renameTarget = null
                                    controller.renameAccount(target, name)
                                }
                            },
                        ),
                        modifier = Modifier
                            .fillMaxWidth()
                            .focusRequester(focusRequester),
                    )
                    Text(
                        "Maksimal 32 karakter. Mengirim ulang sesi Mi akan " +
                            "menyinkronkan label dengan email/HP/ID akun.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        val target = account.label
                        renameTarget = null
                        controller.renameAccount(target, name)
                    },
                    enabled = canSave,
                ) { Text("Simpan") }
            },
            dismissButton = {
                TextButton(onClick = { renameTarget = null }) { Text("Batal") }
            },
        )
    }

    deleteTarget?.let { account ->
        AlertDialog(
            onDismissRequest = { deleteTarget = null },
            shape = MaterialTheme.shapes.extraLarge,
            title = { Text("Hapus akun") },
            text = {
                Text(
                    "Hapus akun \"${account.label}\"? Sesi tersimpan dan riwayat war akun ini ikut terhapus. " +
                        "Akun Mi bisa ditautkan ulang nanti.",
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        val target = account.label
                        deleteTarget = null
                        controller.removeAccount(target)
                    },
                ) { Text("Hapus", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = {
                TextButton(onClick = { deleteTarget = null }) { Text("Batal") }
            },
        )
    }
}

@Composable
private fun BuyCreditCard(controller: LoginController) {
    val context = LocalContext.current
    val state = controller.state
    val busy = state.loading || state.dashboardLoading
    val haptic = LocalHapticFeedback.current
    var buyTarget by remember { mutableStateOf<CreditPackageUi?>(null) }
    var cancelTarget by remember { mutableStateOf<PendingInvoiceServerUi?>(null) }
    val pendingPackageIds = buildSet {
        state.pendingInvoices.forEach { add(it.packageId) }
        state.pendingInvoice?.let { add(it.packageId) }
    }

    AppCard {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(
                "Beli Credit",
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.semantics { heading() },
            )
            Text(
                "Bayar pakai QRIS. Credit masuk otomatis setelah pembayaran terdeteksi.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            when {
                state.packagesLoading && state.packages.isEmpty() -> {
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                    InfoNote("Memuat paket...")
                }
                state.packages.isEmpty() -> {
                    EmptyState(
                        symbol = "Rp",
                        title = "Belum ada paket aktif",
                        message = "Hubungi admin untuk menambah paket credit.",
                    )
                }
                else -> {
                    state.packages.forEach { pkg ->
                        val hasPending = pkg.id in pendingPackageIds
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Column(
                                modifier = Modifier.weight(1f),
                                verticalArrangement = Arrangement.spacedBy(2.dp),
                            ) {
                                Text(
                                    pkg.name,
                                    style = MaterialTheme.typography.titleMedium,
                                    fontWeight = FontWeight.SemiBold,
                                    maxLines = 1,
                                )
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                ) {
                                    Text(
                                        "${pkg.credits} credit",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                    Text(
                                        formatRupiah(pkg.priceIdr),
                                        style = MaterialTheme.typography.bodySmall,
                                        fontWeight = FontWeight.SemiBold,
                                        color = MaterialTheme.colorScheme.primary,
                                    )
                                }
                            }
                            Button(
                                onClick = {
                                    haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                    buyTarget = pkg
                                },
                                enabled = !busy && state.buyingPackageId == null && !hasPending,
                            ) {
                                Text(
                                    when {
                                        state.buyingPackageId == pkg.id -> "Memproses..."
                                        hasPending -> "Menunggu"
                                        else -> "Beli"
                                    },
                                )
                            }
                        }
                    }
                }
            }

            if (state.pendingInvoices.isNotEmpty()) {
                Text(
                    "Menunggu pembayaran",
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                )
                state.pendingInvoices.forEach { inv ->
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(
                            "${inv.packageName.ifBlank { "Paket" }} · ${inv.credits} credit",
                            fontWeight = FontWeight.SemiBold,
                        )
                        Text(
                            "${formatRupiah(inv.amountIdr)} · " + (
                                inv.expiresAtMs?.let { "Berlaku sampai ${formatExpiry(it)}" }
                                    ?: "Menunggu konfirmasi pembayaran"
                                ),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Button(
                                onClick = {
                                    haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                    controller.resumePendingInvoice(inv)
                                },
                                enabled = !busy && state.buyingPackageId == null,
                                modifier = Modifier.weight(1f),
                            ) {
                                Text("Lanjutkan pembayaran")
                            }
                            TextButton(
                                onClick = { cancelTarget = inv },
                                enabled = !busy,
                            ) {
                                Text("Batalkan")
                            }
                        }
                    }
                }
            }
        }
    }

    cancelTarget?.let { inv ->
        AlertDialog(
            onDismissRequest = { cancelTarget = null },
            shape = MaterialTheme.shapes.extraLarge,
            title = { Text("Batalkan pembayaran?") },
            text = {
                Text(
                    "Pembayaran ${formatRupiah(inv.amountIdr)} untuk ${inv.credits} credit akan dibatalkan.",
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        val id = inv.invoiceId
                        cancelTarget = null
                        controller.cancelPendingInvoice(id)
                    },
                ) {
                    Text("Ya, batalkan", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(onClick = { cancelTarget = null }) { Text("Kembali") }
            },
        )
    }

    buyTarget?.let { pkg ->
        AlertDialog(
            onDismissRequest = { buyTarget = null },
            shape = MaterialTheme.shapes.extraLarge,
            title = { Text("Konfirmasi pembelian") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        "${pkg.name} \u00b7 ${pkg.credits} credit",
                        fontWeight = FontWeight.SemiBold,
                    )
                    Text(
                        "Total ${formatRupiah(pkg.priceIdr)}. QRIS akan dibuat dengan nominal yang sudah terisi.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    if (pendingPackageIds.any { it != pkg.id }) {
                        Text(
                            "Pembayaran pending untuk paket lain akan dibatalkan otomatis.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        buyTarget = null
                        controller.buyPackage(pkg)
                    },
                ) {
                    Text("Lanjut bayar")
                }
            },
            dismissButton = {
                TextButton(onClick = { buyTarget = null }) { Text("Batal") }
            },
        )
    }

    state.pendingInvoice?.let { invoice ->
        AlertDialog(
            onDismissRequest = { controller.dismissPendingInvoice() },
            shape = MaterialTheme.shapes.extraLarge,
            title = { Text("Pembayaran") },
            text = {
                Column(
                    modifier = Modifier.verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Text(
                        "${invoice.packageName} \u00b7 ${invoice.credits} credit",
                        fontWeight = FontWeight.SemiBold,
                    )
                    Text(
                        "Scan QRIS berikut, nominal sudah terisi otomatis.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Text(
                        formatRupiah(invoice.amountIdr),
                        style = MaterialTheme.typography.headlineMedium,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.fillMaxWidth(),
                        textAlign = TextAlign.Center,
                    )
                    var linkExpired by remember(invoice.invoiceId) { mutableStateOf(false) }
                    invoice.expiresAtMs?.let { expires ->
                        var nowMs by remember(expires) {
                            mutableLongStateOf(System.currentTimeMillis())
                        }
                        LaunchedEffect(expires) {
                            while (true) {
                                nowMs = System.currentTimeMillis()
                                linkExpired = nowMs >= expires
                                if (linkExpired) break
                                delay(1_000)
                            }
                        }
                        val remainingMs = (expires - nowMs).coerceAtLeast(0)
                        Text(
                            if (remainingMs == 0L) {
                                "Waktu pembayaran habis"
                            } else {
                                "Berlaku sampai ${formatExpiry(expires)} \u00b7 sisa ${formatRemaining(remainingMs)}"
                            },
                            style = MaterialTheme.typography.bodySmall,
                            color = if (remainingMs == 0L) {
                                MaterialTheme.colorScheme.error
                            } else {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            },
                            textAlign = TextAlign.Center,
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    invoice.qrPayload?.let { payload ->
                        val qrBitmap by produceState<Bitmap?>(initialValue = null, payload) {
                            value = qrisAndroidBitmap(payload)
                        }
                        var savedNote by remember(payload) { mutableStateOf<String?>(null) }
                        val bmp = qrBitmap
                        if (bmp != null) {

                            Text(
                                "Scan QR untuk membayar",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                textAlign = TextAlign.Center,
                                modifier = Modifier.fillMaxWidth(),
                            )
                            Box(
                                modifier = Modifier.fillMaxWidth(),
                                contentAlignment = Alignment.Center,
                            ) {
                                Surface(color = Color.White, shape = MaterialTheme.shapes.medium) {
                                    Image(
                                        bitmap = bmp.asImageBitmap(),
                                        contentDescription = "QR pembayaran",
                                        modifier = Modifier
                                            .padding(12.dp)
                                            .size(220.dp),
                                    )
                                }
                            }
                            OutlinedButton(
                                onClick = {
                                    savedNote = saveQrisToGallery(
                                        context,
                                        bmp,
                                        invoice.invoiceId,
                                        invoice.qrKind.ifEmpty { "dinamis" },
                                    )
                                },
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Text("Unduh QR")
                            }
                        }
                        savedNote?.let { note ->
                            Text(
                                note,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                    Text(
                        "Credit masuk otomatis setelah pembayaran terdeteksi " +
                            "(maks \u00b115 detik setelah dibayar), tanpa perlu " +
                            "konfirmasi admin.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    if (state.watchingPayment) {
                        LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                        Text(
                            "Menunggu pembayaran terdeteksi...",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { controller.checkPaymentNow() }) {
                    Text("Saya sudah bayar")
                }
            },
            dismissButton = {
                TextButton(onClick = { controller.dismissPendingInvoice() }) {
                    Text("Tutup")
                }
            },
        )
    }

}

/** Simpan gambar QRIS ke Galeri (Pictures/Miunlock War) agar bisa dipindai dari ewallet lain. */
private fun saveQrisToGallery(
    context: Context,
    bitmap: Bitmap,
    invoiceId: Long,
    suffix: String,
): String {
    val fileName = "qris-miunlock-$invoiceId-$suffix.png"
    val savedPath = "Pictures/Miunlock War/$fileName"
    return try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val values = ContentValues().apply {
                put(MediaStore.Images.Media.DISPLAY_NAME, fileName)
                put(MediaStore.Images.Media.MIME_TYPE, "image/png")
                put(
                    MediaStore.Images.Media.RELATIVE_PATH,
                    Environment.DIRECTORY_PICTURES + "/Miunlock War",
                )
                put(MediaStore.Images.Media.IS_PENDING, 1)
            }
            val uri = context.contentResolver.insert(
                MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                values,
            ) ?: return "Gagal menyimpan QRIS ke galeri."
            val written = context.contentResolver.openOutputStream(uri)?.use { out ->
                bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
            } == true
            if (!written) return "Gagal menyimpan QRIS ke galeri."
            values.clear()
            values.put(MediaStore.Images.Media.IS_PENDING, 0)
            context.contentResolver.update(uri, values, null, null)
            "QRIS tersimpan di Galeri ($savedPath)."
        } else {
            @Suppress("DEPRECATION")
            val dir = File(
                Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_PICTURES),
                "Miunlock War",
            )
            dir.mkdirs()
            val file = File(dir, fileName)
            val written = file.outputStream().use { out ->
                bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
            }
            if (!written) return "Gagal menyimpan QRIS ke galeri."
            MediaScannerConnection.scanFile(context, arrayOf(file.absolutePath), arrayOf("image/png"), null)
            "QRIS tersimpan di Galeri ($savedPath)."
        }
    } catch (error: Exception) {
        "Gagal menyimpan QRIS: ${error.message}"
    }
}

// Waktu transaksi memakai GMT+7 (WIB); GMT+8 hanya untuk jadwal war.
private fun formatRemaining(remainingMs: Long): String {
    val totalSeconds = remainingMs / 1_000
    val hours = totalSeconds / 3_600
    val minutes = (totalSeconds % 3_600) / 60
    val seconds = totalSeconds % 60
    return when {
        hours > 0 -> "$hours jam $minutes menit"
        minutes > 0 -> "$minutes menit $seconds detik"
        else -> "$seconds detik"
    }
}

private fun formatExpiry(epochMs: Long): String {
    val fmt = java.text.SimpleDateFormat("dd MMM HH:mm", java.util.Locale("id", "ID"))
    fmt.timeZone = java.util.TimeZone.getTimeZone("GMT+7")
    return fmt.format(java.util.Date(epochMs))
}

private fun formatRupiah(value: Long): String {
    val negative = value < 0
    val digits = kotlin.math.abs(value).toString()
    val out = StringBuilder()
    digits.forEachIndexed { index, ch ->
        if (index > 0 && (digits.length - index) % 3 == 0) out.append('.')
        out.append(ch)
    }
    return if (negative) "Rp-$out" else "Rp$out"
}

@Composable
private fun EmptyState(symbol: String, title: String, message: String) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 10.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Surface(
            shape = CircleShape,
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
            contentColor = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.size(56.dp),
        ) {
            Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text(
                    symbol,
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.SemiBold,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        Text(
            title,
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
            textAlign = TextAlign.Center,
        )
        Text(
            message,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )
    }
}

@Composable
private fun BalancePanel(
    credits: Long,
    loaded: Boolean,
    refreshing: Boolean,
    enabled: Boolean,
    onRefresh: () -> Unit,
) {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .clip(MaterialTheme.shapes.medium)
            .background(
                Brush.horizontalGradient(
                    listOf(
                        MaterialTheme.colorScheme.primaryContainer,
                        MaterialTheme.colorScheme.tertiaryContainer,
                    ),
                ),
            ),
    ) {
        Column(
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "Saldo credit",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onPrimaryContainer.copy(alpha = 0.78f),
                    modifier = Modifier.weight(1f),
                )
                TextButton(
                    onClick = onRefresh,
                    enabled = enabled && !refreshing,
                    colors = ButtonDefaults.textButtonColors(
                        contentColor = MaterialTheme.colorScheme.onPrimaryContainer,
                        disabledContentColor = MaterialTheme.colorScheme.onPrimaryContainer
                            .copy(alpha = 0.55f),
                    ),
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 8.dp),
                ) {
                    ButtonLabel(
                        text = "Muat ulang",
                        loading = refreshing,
                        loadingText = "Memuat",
                    )
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    if (loaded) "$credits" else "—",
                    style = MaterialTheme.typography.headlineLarge,
                    fontWeight = FontWeight.SemiBold,
                )
                if (loaded) {
                    Spacer(Modifier.width(6.dp))
                    Text("credit", style = MaterialTheme.typography.bodyMedium)
                }
            }
            Text(
                when {
                    !loaded && refreshing -> "Memuat data dari server..."
                    !loaded -> "Data belum dimuat. Tekan Muat ulang."
                    credits > 0 -> "1 credit ditahan setiap menjadwalkan war."
                    else -> "Saldo habis. Beli credit di tab Beli Credit atau hubungi admin."
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onPrimaryContainer.copy(alpha = 0.82f),
            )
        }
    }
}

@Composable
private fun AccountRow(
    account: ClientAccount,
    canWar: Boolean,
    busy: Boolean,
    onWar: () -> Unit,
    onRename: () -> Unit,
    onDelete: () -> Unit,
) {
    val warActive = account.lastStatus == "reserved" ||
        account.lastStatus == "sent" ||
        account.lastStatus == "unknown"
    val warDate = formatWarDate(account.warDate)
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(
            verticalAlignment = Alignment.Top,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Surface(
                shape = CircleShape,
                color = MaterialTheme.colorScheme.secondaryContainer,
                contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
                modifier = Modifier.size(42.dp),
            ) {
                Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Text(
                        account.label.trim().firstOrNull()?.uppercase() ?: "?",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        color = MaterialTheme.colorScheme.onSecondaryContainer,
                    )
                }
            }
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text(
                    account.label,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    account.xiaomiUserId?.let { "ID $it" } ?: "Belum tertaut ke akun Mi",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Button(onClick = onWar, enabled = !busy && canWar && !warActive) {
                Text(
                    when {
                        account.lastStatus == "reserved" -> "Terjadwal"
                        account.lastStatus == "sent" -> "Terkirim"
                        account.lastStatus == "unknown" -> "Tidak pasti"
                        !canWar -> "Butuh credit"
                        else -> "War"
                    },
                )
            }
        }
        if (account.lastStatus != null || warDate != null) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                account.lastStatus?.let { StatusPill(it) }
                if (warDate != null) {
                    Text(
                        "War $warDate",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.weight(1f),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
        account.lastMessage?.takeIf { it.isNotBlank() }?.let { message ->
            InfoNote(message, maxLines = 4)
        }
        HorizontalDivider()
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.End,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextButton(
                onClick = onRename,
                enabled = !busy,
            ) { Text("Ganti nama") }
            TextButton(
                onClick = onDelete,
                enabled = !busy,
            ) {
                Text("Hapus", color = MaterialTheme.colorScheme.error)
            }
        }
    }
}

@Composable
private fun Pill(text: String, color: Color, modifier: Modifier = Modifier) {
    Surface(
        modifier = modifier,
        shape = CircleShape,
        color = color.copy(alpha = 0.12f),
        contentColor = color,
    ) {
        Text(
            text,
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 3.dp),
            style = MaterialTheme.typography.labelSmall,
            color = color,
            maxLines = 1,
        )
    }
}

@Composable
private fun StatusPill(status: String) {
    val color = when (status) {
        "reserved", "sent" -> MaterialTheme.colorScheme.primary
        "success" -> MaterialTheme.colorScheme.tertiary
        "failed" -> MaterialTheme.colorScheme.error
        "unknown" -> MaterialTheme.colorScheme.secondary
        else -> MaterialTheme.colorScheme.outline
    }
    val label = when (status) {
        "reserved" -> "Terjadwal"
        "sent" -> "Terkirim"
        "success" -> "Berhasil"
        "failed" -> "Gagal"
        "unknown" -> "Tidak pasti"
        else -> status
    }
    Pill(label, color)
}

private fun formatWarDate(date: String?): String? {
    val parts = date?.split('-') ?: return null
    if (parts.size != 3) return date
    val months = listOf(
        "Jan", "Feb", "Mar", "Apr", "Mei", "Jun",
        "Jul", "Agu", "Sep", "Okt", "Nov", "Des",
    )
    val month = parts[1].toIntOrNull()?.minus(1)?.let(months::getOrNull) ?: return date
    return "${parts[2].toIntOrNull() ?: parts[2]} $month ${parts[0]}"
}

@Composable
private fun CaptchaDialog(controller: LoginController) {
    val state = controller.state
    val context = LocalContext.current
    val focusRequester = remember { FocusRequester() }
    var code by remember { mutableStateOf("") }
    val errorMessage = state.error
        ?: if (state.captchaError) "Kode captcha salah, coba lagi." else null

    LaunchedEffect(state.captcha) {
        code = ""
    }
    LaunchedEffect(state.captcha, state.loading) {
        if (!state.loading) focusRequester.requestFocus()
    }

    AlertDialog(
        onDismissRequest = { if (!state.loading) controller.dismissCaptcha() },
        shape = MaterialTheme.shapes.extraLarge,
        title = { Text("Verifikasi captcha") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(
                    "Masukkan kode pada gambar untuk melanjutkan.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                state.captcha?.let { bitmap ->
                    Surface(
                        modifier = Modifier.fillMaxWidth(),
                        shape = MaterialTheme.shapes.small,
                        color = Color.White,
                        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                    ) {
                        Image(
                            bitmap = bitmap,
                            contentDescription = "Gambar captcha",
                            contentScale = ContentScale.Fit,
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(96.dp)
                                .padding(6.dp),
                        )
                    }
                }
                errorMessage?.let { InlineError(it) }
                OutlinedTextField(
                    value = code,
                    onValueChange = { value -> code = value.filterNot(Char::isWhitespace) },
                    label = { Text("Kode captcha") },
                    singleLine = true,
                    enabled = !state.loading,
                    isError = errorMessage != null,
                    keyboardOptions = KeyboardOptions(
                        keyboardType = KeyboardType.Text,
                        imeAction = ImeAction.Done,
                        autoCorrectEnabled = false,
                        capitalization = KeyboardCapitalization.None,
                    ),
                    keyboardActions = KeyboardActions(
                        onDone = {
                            if (code.isNotBlank() && !state.loading) {
                                controller.submitCaptcha(context, code)
                            }
                        },
                    ),
                    modifier = Modifier
                        .fillMaxWidth()
                        .focusRequester(focusRequester),
                )
            }
        },
        confirmButton = {
            TextButton(
                onClick = { controller.submitCaptcha(context, code) },
                enabled = code.isNotBlank() && !state.loading,
            ) {
                ButtonLabel(
                    text = "Kirim",
                    loading = state.loading,
                    loadingText = "Memeriksa",
                )
            }
        },
        dismissButton = {
            TextButton(
                onClick = { controller.dismissCaptcha() },
                enabled = !state.loading,
            ) { Text("Batal") }
        },
    )
}

@Composable
private fun VerifyDialog(controller: LoginController, options: List<Int>) {
    val state = controller.state
    val context = LocalContext.current

    AlertDialog(
        onDismissRequest = { if (!state.loading) controller.dismissVerify() },
        shape = MaterialTheme.shapes.extraLarge,
        title = { Text("Verifikasi 2 langkah") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(
                    if (options.isEmpty()) {
                        "Tidak ada metode verifikasi yang didukung."
                    } else {
                        "Pilih tempat kode verifikasi dikirim."
                    },
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                options.forEach { option ->
                    val (title, subtitle, addressType) = when (option) {
                        4 -> Triple("SMS ke HP", "Kode dikirim ke nomor HP terdaftar.", "PH")
                        8 -> Triple("Email", "Kode dikirim ke email akun Mi.", "EM")
                        else -> Triple(
                            "Metode $option",
                            "Metode ini tidak didukung aplikasi.",
                            null,
                        )
                    }
                    val sendingThis = state.loading &&
                        addressType != null &&
                        state.addressType == addressType
                    OutlinedButton(
                        onClick = { controller.chooseVerify(context, option) },
                        enabled = !state.loading && addressType != null,
                        contentPadding = PaddingValues(horizontal = 14.dp, vertical = 10.dp),
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 56.dp),
                    ) {
                        Column(
                            modifier = Modifier.weight(1f),
                            verticalArrangement = Arrangement.spacedBy(2.dp),
                            horizontalAlignment = Alignment.Start,
                        ) {
                            Text(title, style = MaterialTheme.typography.titleSmall)
                            if (subtitle.isNotEmpty()) {
                                Text(
                                    subtitle,
                                    style = MaterialTheme.typography.bodySmall,
                                    color = LocalContentColor.current.copy(alpha = 0.72f),
                                )
                            }
                        }
                        if (sendingThis) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(18.dp),
                                strokeWidth = 2.dp,
                                color = MaterialTheme.colorScheme.primary,
                            )
                        }
                    }
                }
                state.error?.let { InlineError(it) }
            }
        },
        confirmButton = {},
        dismissButton = {
            TextButton(
                onClick = { controller.dismissVerify() },
                enabled = !state.loading,
            ) { Text("Batal") }
        },
    )
}

@Composable
private fun CodeDialog(controller: LoginController) {
    val state = controller.state
    val context = LocalContext.current
    val focusRequester = remember { FocusRequester() }
    var code by remember { mutableStateOf("") }
    var seconds by remember { mutableIntStateOf(state.remaining ?: 0) }
    val isEmail = state.addressType == "EM"
    val destinationLabel = if (isEmail) {
        "Kode dikirim ke email"
    } else {
        "Kode dikirim ke nomor HP"
    }
    val destinationValue = if (isEmail) {
        maskAccount(state.username) ?: "Email akun Mi"
    } else {
        "Nomor HP terdaftar"
    }

    LaunchedEffect(state.loading, state.codeGeneration) {
        if (!state.loading) focusRequester.requestFocus()
    }
    LaunchedEffect(state.codeGeneration, state.remaining) {
        seconds = state.remaining ?: 0
        while (seconds > 0) {
            delay(1000)
            seconds--
        }
    }

    AlertDialog(
        onDismissRequest = { if (!state.loading) controller.dismissCode() },
        shape = MaterialTheme.shapes.extraLarge,
        title = { Text("Kode verifikasi") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Surface(
                    modifier = Modifier.fillMaxWidth(),
                    shape = MaterialTheme.shapes.small,
                    color = MaterialTheme.colorScheme.surfaceContainerLow,
                    border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                ) {
                    Column(
                        modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
                        verticalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        Text(
                            destinationLabel,
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Text(
                            destinationValue,
                            style = MaterialTheme.typography.titleSmall,
                            color = MaterialTheme.colorScheme.onSurface,
                        )
                        if (isEmail) {
                            Text(
                                "Cek juga folder spam bila kode belum masuk.",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }
                state.error?.let { InlineError(it) }
                OutlinedTextField(
                    value = code,
                    onValueChange = { value -> code = value.filter(Char::isDigit) },
                    label = { Text("Kode verifikasi") },
                    singleLine = true,
                    enabled = !state.loading,
                    textStyle = MaterialTheme.typography.titleMedium.copy(letterSpacing = 2.sp),
                    keyboardOptions = KeyboardOptions(
                        keyboardType = KeyboardType.Number,
                        imeAction = ImeAction.Done,
                        autoCorrectEnabled = false,
                    ),
                    keyboardActions = KeyboardActions(
                        onDone = {
                            if (code.isNotBlank() && !state.loading) {
                                controller.submitVerifyCode(context, code)
                            }
                        },
                    ),
                    modifier = Modifier
                        .fillMaxWidth()
                        .focusRequester(focusRequester),
                )
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        if (seconds > 0) {
                            "Kirim ulang dalam $seconds detik"
                        } else {
                            "Belum menerima kode?"
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.weight(1f),
                    )
                    TextButton(
                        onClick = { controller.resendCode(context) },
                        enabled = seconds <= 0 && !state.loading,
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 8.dp),
                    ) {
                        ButtonLabel(
                            text = "Kirim ulang",
                            loading = state.sendingCode,
                            loadingText = "Mengirim",
                        )
                    }
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = { controller.submitVerifyCode(context, code) },
                enabled = code.isNotBlank() && !state.loading,
            ) {
                ButtonLabel(
                    text = "Verifikasi",
                    loading = state.loading && !state.sendingCode,
                    loadingText = "Memeriksa",
                )
            }
        },
        dismissButton = {
            TextButton(
                onClick = { controller.dismissCode() },
                enabled = !state.loading,
            ) { Text("Tutup") }
        },
    )
}

/// Samarkan akun login berbentuk email (`wid*****@gmail.com`); null jika bukan email.
private fun maskAccount(raw: String): String? {
    val value = raw.trim()
    val at = value.indexOf('@')
    if (at <= 0 || at == value.lastIndex) return null
    val local = value.substring(0, at)
    val domain = value.substring(at + 1)
    return "${local.take(3)}*****@$domain"
}
