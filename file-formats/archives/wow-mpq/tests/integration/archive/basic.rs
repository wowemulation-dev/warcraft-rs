//! Basic tests for the wow_mpq library

#[test]
fn test_format_version_values() {
    assert_eq!(wow_mpq::FormatVersion::V1 as u16, 0);
    assert_eq!(wow_mpq::FormatVersion::V2 as u16, 1);
    assert_eq!(wow_mpq::FormatVersion::V3 as u16, 2);
    assert_eq!(wow_mpq::FormatVersion::V4 as u16, 3);
}

#[test]
fn test_sector_size_calculation() {
    assert_eq!(wow_mpq::calculate_sector_size(0), 512);
    assert_eq!(wow_mpq::calculate_sector_size(3), 4096);
    assert_eq!(wow_mpq::calculate_sector_size(8), 131072);
}

#[test]
fn test_signatures() {
    assert_eq!(wow_mpq::signatures::MPQ_ARCHIVE, 0x1A51504D);
    assert_eq!(wow_mpq::signatures::MPQ_USERDATA, 0x1B51504D);
    assert_eq!(wow_mpq::signatures::HET_TABLE, 0x1A544548);
    assert_eq!(wow_mpq::signatures::BET_TABLE, 0x1A544542);
    assert_eq!(wow_mpq::signatures::STRONG_SIGNATURE, *b"NGIS");
}

#[test]
fn test_uncompressed_multi_sector_files_have_no_sector_table() {
    let temp = tempfile::tempdir().unwrap();
    let archive_path = temp.path().join("raw.mpq");
    let data: Vec<u8> = (0..(4096 * 3 + 123))
        .map(|i| ((i * 37 + 11) & 0xFF) as u8)
        .collect();
    let data2: Vec<u8> = (0..(4096 * 2 + 77))
        .map(|i| ((i * 13 + 7) & 0xFF) as u8)
        .collect();

    wow_mpq::ArchiveBuilder::new()
        .block_size(3)
        .add_file_data_with_options(data.clone(), "raw.bin", 0, false, 0)
        .add_file_data_with_options(data2.clone(), "raw-enc.bin", 0, true, 0)
        .build(&archive_path)
        .unwrap();

    let mut archive = wow_mpq::Archive::open(&archive_path).unwrap();
    let entries = archive.list().unwrap();
    for name in ["raw.bin", "raw-enc.bin"] {
        let entry = entries.iter().find(|e| e.name == name).unwrap();
        assert!(!entry.is_compressed());
        assert!(!entry.is_single_unit());
        assert_eq!(entry.compressed_size, entry.size);
    }
    assert_eq!(archive.read_file("raw.bin").unwrap(), data);
    assert_eq!(archive.read_file("raw-enc.bin").unwrap(), data2);
}

#[test]
fn test_v4_extended_table_list_indices_and_rebuild() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source.mpq");
    let payload = b"hello from a V4 extended-table archive".to_vec();
    wow_mpq::ArchiveBuilder::new()
        .version(wow_mpq::FormatVersion::V4)
        .listfile_option(wow_mpq::ListfileOption::Generate)
        .add_file_data(payload.clone(), "hello.txt")
        .build(&source)
        .unwrap();

    let mut archive = wow_mpq::Archive::open(&source).unwrap();
    let entries = archive.list().unwrap();
    let entry = entries.iter().find(|e| e.name == "hello.txt").unwrap();
    let (hash_index, block_index) = entry.table_indices.unwrap();
    assert_eq!(
        block_index, None,
        "HET/BET entries use file index and no classic block index"
    );
    assert_eq!(archive.read_file("hello.txt").unwrap(), payload);
    assert_eq!(
        archive
            .read_file_by_indices(hash_index, block_index)
            .unwrap(),
        payload
    );

    let rebuilt = temp.path().join("rebuilt.mpq");
    let summary = wow_mpq::rebuild_archive(
        &source,
        &rebuilt,
        wow_mpq::RebuildOptions {
            verify: true,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert!(summary.verified);
    let mut rebuilt_archive = wow_mpq::Archive::open(&rebuilt).unwrap();
    assert_eq!(rebuilt_archive.read_file("hello.txt").unwrap(), payload);
}

#[test]
fn test_lazy_open_loads_listfile_on_first_access() {
    let temp = tempfile::tempdir().unwrap();
    let archive_path = temp.path().join("lazy.mpq");
    wow_mpq::ArchiveBuilder::new()
        .add_file_data(b"payload".to_vec(), "hello.txt")
        .build(&archive_path)
        .unwrap();

    let mut archive = wow_mpq::OpenOptions::new()
        .load_tables(false)
        .open(&archive_path)
        .unwrap();

    assert!(archive.find_file("(listfile)").unwrap().is_some());
    assert!(archive.read_file("(listfile)").is_ok());

    let entries = archive.list().unwrap();
    assert!(entries.iter().any(|e| e.name == "hello.txt"));
    assert!(archive.read_file("hello.txt").is_ok());
}

#[test]
fn test_rebuild_empty_listfile_archive() {
    let temp = tempfile::tempdir().unwrap();
    let listfile = temp.path().join("empty-listfile.txt");
    std::fs::write(&listfile, b"").unwrap();
    let source = temp.path().join("empty-listfile.mpq");
    wow_mpq::ArchiveBuilder::new()
        .listfile_option(wow_mpq::ListfileOption::External(listfile))
        .build(&source)
        .unwrap();

    let rebuilt = temp.path().join("rebuilt.mpq");
    let summary = wow_mpq::rebuild_archive(
        &source,
        &rebuilt,
        wow_mpq::RebuildOptions {
            verify: true,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert!(summary.verified);
    let archive = wow_mpq::Archive::open(&rebuilt).unwrap();
    assert!(archive.find_file("(listfile)").unwrap().is_some());
}
