package app.peeper.mobile

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import app.peeper.mobile.ui.PeeperRoot
import app.peeper.mobile.ui.theme.PeeperTheme

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val app = application as PeeperApp
        setContent {
            PeeperTheme {
                PeeperRoot(app.repository, app.decoders)
            }
        }
    }
}
