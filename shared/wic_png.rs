use windows::Win32::Graphics::Imaging::{
    GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, IWICBitmap, IWICImagingFactory,
    WICBitmapEncoderNoCache, WICConvertBitmapSource,
};
use windows::Win32::System::Com::{STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows_core::Result;

pub(super) fn encode(factory: &IWICImagingFactory, bitmap: &IWICBitmap) -> Result<Vec<u8>> {
    // SAFETY: calls on live objects of this thread; the buffer is as long as said and lives through the call.
    unsafe {
        let bitmap = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, bitmap)?;
        let stream = SHCreateMemStream(None).ok_or_else(windows_core::Error::from_thread)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows_core::Error::empty)?;
        frame.Initialize(None)?;
        frame.WriteSource(&bitmap, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut png = vec![0u8; stat.cbSize as usize];
        let mut read = 0;
        let length = png.len() as u32;
        stream
            .Read(png.as_mut_ptr().cast(), length, Some(&mut read))
            .ok()?;
        png.truncate(read as usize);
        Ok(png)
    }
}
