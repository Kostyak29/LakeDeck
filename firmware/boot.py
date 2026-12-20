import supervisor

# Optional: give the USB HID device a nice name
supervisor.set_usb_identification(
    manufacturer="LAKE DIY",
    product="LAKE Macropad 3x3",
)

# Enable dual USB CDC (console + raw binary data channel for LAKE Deck Host Mode)
try:
    import usb_cdc
    usb_cdc.enable(console=True, data=True)
except Exception:
    pass
