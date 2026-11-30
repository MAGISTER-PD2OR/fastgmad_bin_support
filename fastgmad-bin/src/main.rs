#![allow(clippy::unnecessary_literal_unwrap)]

use fastgmad::{
	bin_prelude::*,
	create::{CreateGmaConfig, CreateGmadOut},
	error::{FastGmadError, FastGmadErrorKind},
	extract::{ExtractGmaConfig, ExtractGmadIn},
	workshop::{WorkshopPublishConfig, WorkshopUpdateConfig},
};
use std::{
	ffi::OsStr,
	fs::{File, OpenOptions},
	io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
	path::{Path, PathBuf},
	time::{Instant, SystemTime, UNIX_EPOCH},
};

use lzma_rs::decompress::Options as LzmaOptions;

fn main() {
	log::set_logger({
		log::set_max_level(log::LevelFilter::Info);

		struct Logger(Instant);
		impl log::Log for Logger {
			fn enabled(&self, metadata: &log::Metadata) -> bool {
				metadata.level() <= log::Level::Info
			}

			fn log(&self, record: &log::Record) {
				let level = match record.level() {
					log::Level::Info => {
						eprintln!("[+{:?}] {}", self.0.elapsed(), record.args());
						return;
					}
					log::Level::Warn => "WARN: ",
					log::Level::Error => "ERROR: ",
					log::Level::Debug => "DEBUG: ",
					log::Level::Trace => "TRACE: ",
				};
				eprintln!("{level}{}", record.args());
			}

			fn flush(&self) {
				std::io::stderr().lock().flush().ok();
			}
		}
		Box::leak(Box::new(Logger(Instant::now())))
	})
	.unwrap();

	eprintln!(concat!(
		"fastgmad v",
		env!("CARGO_PKG_VERSION"),
		" by Billy\nhttps://github.com/WilliamVenner/fastgmad\n",
		"Prefer to use a GUI? Check out https://github.com/WilliamVenner/gmpublisher\n"
	));

	match bin() {
		Ok(()) => {}

		Err(FastGmadBinError::FastGmadError(FastGmadError {
			kind: FastGmadErrorKind::Libloading(err),
			..
		})) => {
			eprintln!();
			log::error!("Error loading shared libraries for Workshop publishing: {err}");
			if cfg!(target_os = "windows") {
				log::error!("fastgmad comes with two additional DLLs: steam_api64.dll and fastgmad_publish.dll");
				log::error!("Make sure these DLL files are present in the same directory as fastgmad, otherwise Workshop publishing will not work");
			} else if cfg!(target_os = "linux") {
				log::error!("fastgmad comes with two additional shared libraries: libsteam_api.so and libfastgmad_publish.so");
				log::error!(
					"Make sure these shared libraries are present in the same directory & dynamic linker search path as fastgmad, otherwise Workshop publishing will not work"
				);
			} else if cfg!(target_os = "macos") {
				log::error!("fastgmad comes with two additional shared libraries: libsteam_api.dylib and libfastgmad_publish.dylib");
				log::error!(
					"Make sure these shared libraries are present in the same directory as fastgmad, otherwise Workshop publishing will not work"
				);
			} else {
				log::error!("fastgmad comes with two additional shared libraries");
				log::error!(
					"Make sure these shared libraries are present in the same directory & dynamic linker search path as fastgmad, otherwise Workshop publishing will not work"
				);
			}
			log::error!(
				"Additionally, it is not recommended to install fastgmad directly in the bin directory of Garry's Mod, as Garry's Mod itself may use a different version of the Steam API and updates can break this. If you have done this, and replaced files in the process, you may have broken your game and will need to verify integrity cache."
			);

			#[cfg(debug_assertions)]
			{
				eprintln!();
				log::error!(
					"DEBUG ASSERTIONS ARE ON: If you're developing fastgmad, don't forget to type `cargo build --all --features binary` to generate the dependencies. Also, you need to `cargo run` with `--features binary`"
				);
			}

			eprintln!();
			Err(err).unwrap()
		}

		Err(FastGmadBinError::FastGmadError(err)) => {
			eprintln!();
			log::error!("{err}\n");
			Err::<(), _>(err).unwrap();
		}

		Err(FastGmadBinError::PrintHelp(msg)) => {
			if let Some(msg) = msg {
				log::error!("{msg}\n");
			}

			eprintln!("{}", include_str!("usage.txt"));
		}
	}
}

fn bin() -> Result<(), FastGmadBinError> {
	let mut exit = || {
		log::info!("Finished");
		std::process::exit(0);
	};

	let mut args = std::env::args_os().skip(1);

	let cmd = args.next().ok_or(PrintHelp(None))?;
	let path = Path::new(&cmd);

	if path.is_dir() {
		// The first argument is a path to a directory
		// Create a GMA from it
		let out = path.with_extension("gma");
		create(
			CreateGmaConfig {
				folder: PathBuf::from(cmd),
				..Default::default()
			},
			CreateGmadOut::File(out),
			&mut exit,
		)
	} else if path.is_file() && is_supported_archive(path) {
		// The first argument is a GMA or a Steam legacy .bin archive
		// Extract it
		extract(
			ExtractGmaConfig {
				out: path.with_extension(""),
				..Default::default()
			},
			ExtractGmadIn::File(PathBuf::from(cmd)),
			&mut exit,
		)
	} else {
		match cmd.to_str() {
			Some("create") => {
				let (conf, out) = CreateGmaConfig::from_args(std::env::args_os().skip(2))?;
				create(conf, out, &mut exit)
			}

			Some("extract") => {
				let (conf, r#in) = ExtractGmaConfig::from_args()?;
				extract(conf, r#in, &mut exit)
			}

			Some("publish") => publish(WorkshopPublishConfig::from_args()?),

			Some("update") => update(WorkshopUpdateConfig::from_args()?),

			_ => Err(FastGmadBinError::PrintHelp(None)),
		}
	}
}

fn create(conf: CreateGmaConfig, out: CreateGmadOut, exit: &mut impl FnMut()) -> Result<(), FastGmadBinError> {
	match out {
		CreateGmadOut::File(path) => {
			log::info!("Opening output file...");
			let mut w = BufWriter::new(File::create(&path).map_err(|error| FastGmadError {
				kind: FastGmadErrorKind::PathIoError { path, error },
				context: Some("opening output file".to_string()),
			})?);
			fastgmad::create::seekable_create_gma_with_done_callback(&conf, &mut w, exit)?;
		}

		CreateGmadOut::Stdout => {
			let mut w = std::io::stdout().lock();
			if conf.max_io_threads.get() != 1 {
				log::warn!("Writing to stdout cannot take advantage of multithreading; ignoring -max-io-threads");
			}

			fastgmad::create::create_gma_with_done_callback(&conf, &mut w, exit)?;
		}
	}
	Ok(())
}

fn extract(conf: ExtractGmaConfig, r#in: ExtractGmadIn, exit: &mut impl FnMut()) -> Result<(), FastGmadBinError> {
	match r#in {
		ExtractGmadIn::File(path) => {
			if is_legacy_bin(&path) {
				log::info!("Steam legacy .bin detected; decompressing its LZMA payload...");
				let temporary_gma = decompress_legacy_bin(&path)?;
				log::info!("Extracting the GMA stored inside the .bin archive...");
				let mut r = BufReader::new(open_input(&temporary_gma.path, "opening decompressed GMA")?);
				// Do not invoke the regular process::exit callback here: it would skip
				// Rust destructors and leave the temporary GMA behind.
				let mut no_exit = || {};
				fastgmad::extract::extract_gma_with_done_callback(&conf, &mut r, &mut no_exit)?;
				drop(r);
				drop(temporary_gma);
				exit();
			} else {
				log::info!("Opening input file...");
				let mut r = BufReader::new(open_input(&path, "opening input file")?);
				fastgmad::extract::extract_gma_with_done_callback(&conf, &mut r, exit)?;
			}
		}

		ExtractGmadIn::Stdin => {
			let mut r = std::io::stdin().lock();
			fastgmad::extract::extract_gma_with_done_callback(&conf, &mut r, exit)?;
		}
	}
	Ok(())
}

const MAX_LEGACY_UNPACKED_SIZE: u64 = 8 * 1024 * 1024 * 1024;
const MAX_LZMA_DICTIONARY_SIZE: u32 = 512 * 1024 * 1024;

struct TemporaryGma {
	path: PathBuf,
}

impl Drop for TemporaryGma {
	fn drop(&mut self) {
		let _ = std::fs::remove_file(&self.path);
	}
}

fn is_supported_archive(path: &Path) -> bool {
	is_gma(path) || is_legacy_bin(path)
}

fn is_gma(path: &Path) -> bool {
	path.extension()
		.and_then(OsStr::to_str)
		.is_some_and(|extension| extension.eq_ignore_ascii_case("gma"))
}

fn is_legacy_bin(path: &Path) -> bool {
	path.extension()
		.and_then(OsStr::to_str)
		.is_some_and(|extension| extension.eq_ignore_ascii_case("bin"))
}

fn open_input(path: &Path, context: &str) -> Result<File, FastGmadError> {
	File::open(path).map_err(|error| FastGmadError {
		kind: FastGmadErrorKind::PathIoError {
			path: path.to_path_buf(),
			error,
		},
		context: Some(context.to_string()),
	})
}

fn legacy_bin_error(path: &Path, message: impl Into<String>) -> FastGmadBinError {
	FastGmadError {
		kind: FastGmadErrorKind::PathIoError {
			path: path.to_path_buf(),
			error: io::Error::new(io::ErrorKind::InvalidData, message.into()),
		},
		context: Some("reading Garry's Mod legacy .bin archive".to_string()),
	}
	.into()
}

fn create_temporary_gma() -> io::Result<(PathBuf, File)> {
	let timestamp = SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.unwrap_or_default()
		.as_nanos();

	for attempt in 0..100u32 {
		let path = std::env::temp_dir().join(format!(
			"fastgmad_{}_{}_{}.gma",
			std::process::id(),
			timestamp,
			attempt
		));
		match OpenOptions::new().read(true).write(true).create_new(true).open(&path) {
			Ok(file) => return Ok((path, file)),
			Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
			Err(error) => return Err(error),
		}
	}

	Err(io::Error::new(
		io::ErrorKind::AlreadyExists,
		"could not create a unique temporary GMA file",
	))
}

fn decompress_legacy_bin(path: &Path) -> Result<TemporaryGma, FastGmadBinError> {
	let mut input = open_input(path, "opening legacy .bin file")?;
	let input_size = input
		.metadata()
		.map_err(|error| FastGmadError {
			kind: FastGmadErrorKind::PathIoError {
				path: path.to_path_buf(),
				error,
			},
			context: Some("reading legacy .bin file size".to_string()),
		})?
		.len();

	if input_size < 13 {
		return Err(legacy_bin_error(path, "file is too small to contain an LZMA header"));
	}

	let mut header = [0u8; 13];
	input.read_exact(&mut header).map_err(|error| FastGmadError {
		kind: FastGmadErrorKind::PathIoError {
			path: path.to_path_buf(),
			error,
		},
		context: Some("reading legacy .bin LZMA header".to_string()),
	})?;

	let dictionary_size = u32::from_le_bytes([header[1], header[2], header[3], header[4]]);
	let unpacked_size = u64::from_le_bytes([
		header[5], header[6], header[7], header[8], header[9], header[10], header[11], header[12],
	]);

	if unpacked_size == 0 || unpacked_size == u64::MAX || unpacked_size > MAX_LEGACY_UNPACKED_SIZE {
		return Err(legacy_bin_error(
			path,
			format!("invalid or unsupported unpacked size in LZMA header: {unpacked_size} bytes"),
		));
	}
	if dictionary_size == 0 || dictionary_size > MAX_LZMA_DICTIONARY_SIZE {
		return Err(legacy_bin_error(
			path,
			format!("LZMA dictionary size is invalid or too large: {dictionary_size} bytes"),
		));
	}

	input.seek(SeekFrom::Start(0)).map_err(|error| FastGmadError {
		kind: FastGmadErrorKind::PathIoError {
			path: path.to_path_buf(),
			error,
		},
		context: Some("rewinding legacy .bin file".to_string()),
	})?;

	let (temporary_path, temporary_file) = create_temporary_gma().map_err(|error| FastGmadError {
		kind: FastGmadErrorKind::PathIoError {
			path: std::env::temp_dir(),
			error,
		},
		context: Some("creating temporary GMA file".to_string()),
	})?;
	let temporary_gma = TemporaryGma { path: temporary_path };

	// Decode LZMA-Alone in one pass. Steam legacy .bin files include an
	// additional 8-byte footer after the compressed stream, so use the exact
	// uncompressed length from the 13-byte LZMA header rather than treating
	// the file as an open-ended stream.
	log::info!("LZMA header: {unpacked_size} bytes unpacked, {dictionary_size} bytes dictionary");
	let options = LzmaOptions {
		memlimit: Some(MAX_LZMA_DICTIONARY_SIZE as usize),
		..LzmaOptions::default()
	};
	let mut output = BufWriter::new(temporary_file);
	lzma_rs::lzma_decompress_with_options(&mut BufReader::new(input), &mut output, &options).map_err(|error| {
		FastGmadError {
			kind: FastGmadErrorKind::PathIoError {
				path: path.to_path_buf(),
				error: io::Error::new(io::ErrorKind::InvalidData, format!("LZMA decompression failed: {error:?}")),
			},
			context: Some("decompressing legacy .bin payload".to_string()),
		}
	})?;
	output.flush().map_err(|error| FastGmadError {
		kind: FastGmadErrorKind::PathIoError {
			path: temporary_gma.path.clone(),
			error,
		},
		context: Some("flushing decompressed GMA file".to_string()),
	})?;
	drop(output);

	// Re-open the finished file for validation. This also guarantees that all
	// buffered output has been released before checking its length and header.
	let mut output = File::open(&temporary_gma.path).map_err(|error| FastGmadError {
		kind: FastGmadErrorKind::PathIoError {
			path: temporary_gma.path.clone(),
			error,
		},
		context: Some("reopening decompressed GMA file".to_string()),
	})?;
	let actual_size = output.metadata().map_err(|error| FastGmadError {
		kind: FastGmadErrorKind::PathIoError {
			path: temporary_gma.path.clone(),
			error,
		},
		context: Some("checking decompressed GMA size".to_string()),
	})?.len();
	if actual_size != unpacked_size {
		return Err(legacy_bin_error(
			path,
			format!("decompressed size mismatch: expected {unpacked_size} bytes, got {actual_size}"),
		));
	}

	let mut magic = [0u8; 4];
	output.read_exact(&mut magic).map_err(|error| FastGmadError {
		kind: FastGmadErrorKind::PathIoError {
			path: temporary_gma.path.clone(),
			error,
		},
		context: Some("reading decompressed GMA signature".to_string()),
	})?;
	if &magic != b"GMAD" {
		return Err(legacy_bin_error(path, "decompressed payload is not a valid GMA archive (GMAD signature not found)"));
	}

	log::info!("Legacy .bin decompressed successfully ({actual_size} bytes)");
	Ok(temporary_gma)
}

#[cfg(feature = "binary")]
fn publish(conf: WorkshopPublishConfig) -> Result<(), FastGmadBinError> {
	// TODO allow both creation+publishing in a single command
	let id = fastgmad::workshop::publish_gma(&conf)?;
	println!("{}", id);
	log::info!("Published to https://steamcommunity.com/sharedfiles/filedetails/?id={}", id);
	Ok(())
}

#[cfg(feature = "binary")]
fn update(conf: WorkshopUpdateConfig) -> Result<(), FastGmadBinError> {
	log::warn!(
		">> You are UPDATING the Workshop item https://steamcommunity.com/sharedfiles/filedetails/?id={} <<\n",
		conf.id
	);
	fastgmad::workshop::update_gma(&conf)?;
	println!("{}", conf.id);
	log::info!("Updated https://steamcommunity.com/sharedfiles/filedetails/?id={}", conf.id);
	Ok(())
}

enum FastGmadBinError {
	FastGmadError(FastGmadError),
	PrintHelp(Option<&'static str>),
}
impl From<FastGmadError> for FastGmadBinError {
	fn from(e: FastGmadError) -> Self {
		Self::FastGmadError(e)
	}
}
impl From<PrintHelp> for FastGmadBinError {
	fn from(e: PrintHelp) -> Self {
		Self::PrintHelp(e.0)
	}
}
