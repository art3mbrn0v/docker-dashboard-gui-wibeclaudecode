<?php
// Shows whether PHP reaches the database. Put your own pages here instead.
$db = new mysqli(
    getenv('DB_HOST'),
    getenv('DB_USER'),
    getenv('DB_PASSWORD'),
    getenv('DB_NAME')
);
$version = htmlspecialchars($db->server_info);
?>
<!DOCTYPE html>
<html lang="en">
<title>It works</title>
<h1>It works</h1>
<p>PHP <?= PHP_VERSION ?> has reached the database <?= $version ?>.</p>
</html>
