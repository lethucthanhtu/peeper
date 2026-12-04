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
        val repository = (application as PeeperApp).repository
        setContent {
            PeeperTheme {
                PeeperRoot(repository)
            }
        }
    }
}
