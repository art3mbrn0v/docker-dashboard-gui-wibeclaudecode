//! What is worth knowing about common images: the port they listen on, and the variables
//! by which some of them find a database.

/// The last part of the name and the port inside the container.
const PORTS: &[(&str, u16)] = &[
    ("mariadb", 3306),
    ("mysql", 3306),
    ("postgres", 5432),
    ("postgis", 5432),
    ("redis", 6379),
    ("valkey", 6379),
    ("mongo", 27017),
    ("memcached", 11211),
    ("rabbitmq", 5672),
    ("nats", 4222),
    ("eclipse-mosquitto", 1883),
    ("elasticsearch", 9200),
    ("opensearch", 9200),
    ("nginx", 80),
    ("httpd", 80),
    ("caddy", 80),
    ("traefik", 80),
    ("wordpress", 80),
    ("nextcloud", 80),
    ("phpmyadmin", 80),
    ("adminer", 8080),
];

const MYSQL: &[&str] = &["mariadb", "mysql"];
const POSTGRES: &[&str] = &["postgres", "postgis"];
const REDIS: &[&str] = &["redis", "valkey"];

/// Image, what it uses, and the variable for the name of the other container.
const VARIABLES: &[(&str, &[&str], &str)] = &[
    ("wordpress", MYSQL, "WORDPRESS_DB_HOST"),
    ("phpmyadmin", MYSQL, "PMA_HOST"),
    ("adminer", MYSQL, "ADMINER_DEFAULT_SERVER"),
    ("adminer", POSTGRES, "ADMINER_DEFAULT_SERVER"),
    ("nextcloud", MYSQL, "MYSQL_HOST"),
    ("nextcloud", POSTGRES, "POSTGRES_HOST"),
    ("nextcloud", REDIS, "REDIS_HOST"),
    ("ghost", MYSQL, "database__connection__host"),
    ("mongo-express", &["mongo"], "ME_CONFIG_MONGODB_SERVER"),
];

/// "registry.local:5000/team/redis:8-alpine" is "redis".
fn short_name(image: &str) -> &str {
    let last = image.rsplit('/').next().unwrap_or(image);
    let end = last.find([':', '@']).unwrap_or(last.len());
    &last[..end]
}

pub fn port(image: &str) -> Option<u16> {
    let name = short_name(image);
    if name == "php" {
        return Some(if image.contains("fpm") { 9000 } else { 80 });
    }
    let known = PORTS.iter().find(|(known, _)| *known == name);
    known.map(|(_, port)| *port)
}

/// The variable of `user` that has to hold the name of a container of `used`.
pub fn variable(user: &str, used: &str) -> Option<&'static str> {
    let (user, used) = (short_name(user), short_name(used));
    let fits = VARIABLES
        .iter()
        .find(|(image, others, _)| *image == user && others.contains(&used));
    fits.map(|(_, _, variable)| *variable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_are_known_with_and_without_registry_and_tag() {
        assert_eq!(port("mariadb"), Some(3306));
        assert_eq!(port("registry.local:5000/team/redis:8-alpine"), Some(6379));
        assert_eq!(port("php:8.4-fpm"), Some(9000));
        assert_eq!(port("php:8.4-apache"), Some(80));
        assert_eq!(port("my-redis"), None);
        assert_eq!(
            variable("wordpress:6", "mariadb:11"),
            Some("WORDPRESS_DB_HOST")
        );
        assert_eq!(variable("wordpress:6", "postgres:18"), None);
    }
}
