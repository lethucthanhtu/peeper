package app.peeper.mobile.video

import android.graphics.RenderEffect
import android.graphics.RuntimeShader
import androidx.annotation.RequiresApi

/**
 * A light sharpen for the zoomed picture, the phone's counterpart of the desktop Lanczos plus
 * contrast-adaptive sharpen pass (ADR-0053). It runs on the already scaled picture, so it
 * works on the pixels the user sees. The result is clamped to the range of the four
 * neighbours, which keeps it from ringing around hard edges.
 */
@RequiresApi(33)
internal object SharpenEffect {
    private const val AMOUNT = 0.3f

    private const val SRC = """
        uniform shader content;
        uniform float amount;
        half4 main(float2 xy) {
            half4 c = content.eval(xy);
            half4 u = content.eval(xy + float2(0.0, -1.0));
            half4 d = content.eval(xy + float2(0.0, 1.0));
            half4 l = content.eval(xy + float2(-1.0, 0.0));
            half4 r = content.eval(xy + float2(1.0, 0.0));
            half4 lo = min(c, min(min(u, d), min(l, r)));
            half4 hi = max(c, max(max(u, d), max(l, r)));
            half3 s = c.rgb + half(amount) * (4.0 * c.rgb - u.rgb - d.rgb - l.rgb - r.rgb);
            return half4(clamp(s, lo.rgb, hi.rgb), c.a);
        }
    """

    fun create(): RenderEffect {
        val shader = RuntimeShader(SRC)
        shader.setFloatUniform("amount", AMOUNT)
        return RenderEffect.createRuntimeShaderEffect(shader, "content")
    }
}
