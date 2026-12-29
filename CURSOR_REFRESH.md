# Independent cursor refresh

The Mac polls at 240 Hz and sends position changes of at least a quarter
point on either axis. A new cursor shape must persist for 90 ms. The first
sprite after reconnect is sent without that delay.

On ProMotion iPhone and iPad, visible cursor movement asks for up to 120 Hz
through the same panel request used for moving video on iPhone. The cursor
still draws immediately at 60 Hz or in Low Power Mode. Video encoding,
hardware report rates and scroll tuning are unchanged.

## 简体中文

Mac 每秒采样 240 次，横向或纵向移动达到四分之一点就发送新位置。
光标形状变化持续 90 毫秒后才更新，重新连接后的首个光标图像无需等待。

支持 ProMotion 的 iPhone 和 iPad 在光标移动时会请求最高 120 Hz 刷新率，
与 iPhone 视频共用同一个刷新请求。60 Hz 屏幕和低电量模式仍可正常显示
光标。视频编码、硬件上报频率和触控板滚动调校保持不变。
